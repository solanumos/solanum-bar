use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use serde_json::Value;
use solanum_common::look::gtk::prelude::*;
use solanum_common::look::{self, Page, Row, gtk};
use solanum_common::status::Status;
use solanum_common::words::t;

use crate::feed::later;
use crate::files;
use crate::items::{Act, Item, Items};
use crate::shell::{Shell, there};
use crate::tool::{json, keep, run, words};
use crate::top;

const PHONE: &str = "solanum-phone";
const TRUST: &str = "solanum-trust";
const STORE: &str = "solanum-software";
const EVERY: Duration = Duration::from_secs(2);

#[derive(Clone)]
struct One {
    id: String,
    name: String,
    key: String,
    paired: bool,
    reachable: bool,
    asked: bool,
    asking: bool,
    charging: bool,
    battery: Option<u64>,
}

#[derive(Default)]
struct News {
    failed: Option<String>,
    installed: bool,
    running: bool,
    phones: Vec<One>,
    away_on: Option<String>,
}

struct Panel {
    shell: Rc<Shell>,
    title: Row,
    get: Row,
    trust: Row,
    stands: RefCell<Row>,
    items: Rc<Items>,
    phones: RefCell<Vec<One>>,
    woken: Cell<bool>,
    asked: Cell<bool>,
}

fn one(value: &Value) -> One {
    let word = |key: &str| value[key].as_str().unwrap_or_default().to_string();
    let yes = |key: &str| value[key] == true;
    One {
        id: word("id"),
        name: word("name"),
        key: word("key"),
        paired: yes("paired"),
        reachable: yes("reachable"),
        asked: yes("asked"),
        asking: yes("asking"),
        charging: yes("charging"),
        battery: value["battery"].as_u64(),
    }
}

fn read() -> News {
    if !there(PHONE) {
        return News::default();
    }
    let found = match json(PHONE, &["--json"]) {
        Ok(found) => found,
        Err(why) => {
            return News {
                failed: Some(why),
                ..News::default()
            };
        }
    };
    let network = there(TRUST)
        .then(|| json(TRUST, &["--json"]).ok())
        .flatten();
    let away = network.filter(|network| network["trusted"] != true && network["trustable"] == true);
    News {
        failed: None,
        installed: found["installed"] == true,
        running: found["running"] == true,
        phones: found["phones"]
            .as_array()
            .into_iter()
            .flatten()
            .map(one)
            .collect(),
        away_on: away.and_then(|network| network["network"].as_str().map(str::to_string)),
    }
}

impl One {
    fn help(&self) -> String {
        if self.asking || self.asked {
            let same = "Pair only if it shows the same key: %s";
            return t(same, &[&self.key]);
        }
        match (self.paired, self.reachable, self.battery) {
            (false, ..) => t("Not paired", &[]),
            (_, false, _) => t("Out of reach", &[]),
            (_, _, None) => t("In reach", &[]),
            (_, _, Some(battery)) if self.charging => t("Battery %d%%, charging", &[&battery]),
            (_, _, Some(battery)) => t("Battery %d%%", &[&battery]),
        }
    }

    fn verb(&self) -> &'static str {
        match (self.asking, self.asked, self.paired, self.reachable) {
            (true, ..) => "accept",
            (_, true, ..) => "cancel",
            (_, _, false, _) => "pair",
            (_, _, true, true) => "ring",
            (_, _, true, false) => "",
        }
    }

    fn item(&self) -> Item {
        let press = match self.verb() {
            "accept" => "Accept",
            "cancel" => "Cancel",
            "pair" => "Pair",
            "ring" => "Ring",
            _ => "",
        };
        Item {
            id: self.id.clone(),
            label: self.name.clone(),
            word: match self.asking {
                true => t("Wants to pair", &[]),
                false => String::new(),
            },
            help: self.help(),
            figure: String::new(),
            press: match press {
                "" => String::new(),
                press => t(press, &[]),
            },
            more: self.paired || self.asking,
            on: self.reachable,
        }
    }
}

impl Panel {
    fn words(&self, news: &News) -> String {
        if let Some(why) = &news.failed {
            return why.clone();
        }
        let words = match news {
            News {
                installed: false, ..
            } => "Phones need KDE Connect, which isn't installed",
            News { running: false, .. } => "Starting KDE Connect",
            News { phones, .. } if phones.is_empty() => {
                "No phone yet: open KDE Connect on yours, on this network"
            }
            _ => "",
        };
        match words {
            "" => String::new(),
            words => t(words, &[]),
        }
    }

    fn show(&self, news: News) {
        top::tell(&self.title, &self.words(&news));
        let missing = !news.installed && news.failed.is_none();
        self.get.set_visible(missing && there(STORE));
        if news.installed && !news.running && !self.woken.replace(true) {
            later(|| run(PHONE, &words(&["wake"]), None), |_| {});
        }
        self.trust
            .set_visible(news.installed && news.away_on.is_some());
        if let Some(network) = &news.away_on {
            let away = "Phones can't reach this computer on %s until you trust it";
            self.trust.clone().help(&t(away, &[network]));
        }
        let items: Vec<Item> = news.phones.iter().map(One::item).collect();
        self.items.show(&items);
        self.phones.replace(news.phones);
        match self.items.first() {
            Some(first) if !self.asked.replace(true) => {
                first.grab_focus();
            }
            None if !self.asked.get() => self.start(),
            _ => {}
        }
    }

    fn start(&self) {
        let before = self.stands.borrow().clone();
        let focus = gtk::prelude::RootExt::focus(&self.shell.window);
        if focus.is_some_and(|focus| focus != before) {
            return;
        }
        let mut offers = [&self.get, &self.trust].into_iter();
        if let Some(row) = offers.find(|row| row.get_visible()) {
            row.grab_focus();
            self.stands.replace(row.clone());
        }
    }

    fn press(self: &Rc<Self>, id: &str, act: Act) {
        let phone = self
            .phones
            .borrow()
            .iter()
            .find(|one| one.id == id)
            .cloned();
        let Some(phone) = phone else {
            return;
        };
        if act == Act::More {
            self.open(&phone);
            return;
        }
        let (items, args) = (self.items.clone(), words(&[phone.verb(), id]));
        later(
            move || run(PHONE, &args, None),
            move |done| match done {
                Ok(()) => items.hush(&phone.id),
                Err(why) => items.say(&phone.id, Status::Fail, &why),
            },
        );
    }

    fn open(self: &Rc<Self>, phone: &One) {
        let (_, page) = self.shell.view("phone", &phone.name);
        if phone.asking {
            act(&page, "Say no to it", &["cancel", &phone.id]);
            return;
        }
        if phone.reachable {
            act(&page, "Make it ring", &["ring", &phone.id]);
            let copied = "Send it what you copied";
            act(&page, copied, &["clipboard", &phone.id]);
            self.send(&page, phone);
        }
        let row = Row::button(&t("Unpair this phone", &[]), "");
        let (weak, own) = (self.shell.weak(), row.downgrade());
        let (id, name) = (phone.id.clone(), phone.name.clone());
        page.add(&row.on_change(move |_| {
            let (Some(shell), Some(row)) = (weak.upgrade(), own.upgrade()) else {
                return;
            };
            let question = t("Unpair %s?", &[&name]);
            let args = words(&["unpair", &id]);
            look::choose(
                &shell.window,
                &question,
                &[&t("Unpair", &[])],
                move |answer| {
                    if answer.is_some() {
                        keep(&row, &t("Unpaired", &[]), PHONE, args);
                    }
                },
            );
        }));
    }

    fn send(&self, page: &Page, phone: &One) {
        let row = Row::button(&t("Send it files", &[]), "");
        let (weak, phone) = (self.shell.weak(), phone.clone());
        page.add(&row.on_change(move |_| {
            let Some(shell) = weak.upgrade() else {
                return;
            };
            let (title, phone) = (t("Files for %s", &[&phone.name]), phone.clone());
            files::choose(&shell, &title, &[], move |shell, chosen| {
                let mut args = words(&["send", &phone.id]);
                args.extend(
                    chosen
                        .iter()
                        .map(|file| file.to_string_lossy().into_owned()),
                );
                later(
                    move || run(PHONE, &args, None),
                    move |done| {
                        let sent = t("On their way to %s", &[&phone.name]);
                        files::tell(shell, &t("Phone", &[]), done.map(|()| sent));
                    },
                );
            });
        }));
    }
}

fn act(page: &Page, label: &str, args: &[&str]) {
    let row = Row::button(&t(label, &[]), "");
    let (own, args) = (row.downgrade(), words(args));
    page.add(&row.on_change(move |_| {
        if let Some(row) = own.upgrade() {
            keep(&row, &t("Done", &[]), PHONE, args.clone());
        }
    }));
}

pub fn build(shell: &Rc<Shell>) {
    let frame = shell.frame();
    let words_of = t("Phones", &[]);
    let title = top::title(&frame, &words_of);
    let page = frame.page("phone", &words_of, "");
    let above = Shell::section(&page, "");
    let weak = shell.weak();
    let get = Row::button(&t("Get KDE Connect", &[]), "");
    let get = get.on_change(move |_| {
        if let Some(shell) = weak.upgrade() {
            shell.leave(STORE, &["open", "apps", "kdeconnect"]);
        }
    });
    get.set_visible(false);
    page.add(&get);
    let trust = Row::button(&t("Trust this network", &[]), "");
    let own = trust.downgrade();
    let trust = trust.on_change(move |_| {
        if let Some(row) = own.upgrade() {
            keep(&row, "", TRUST, words(&["on"]));
        }
    });
    trust.set_visible(false);
    page.add(&trust);
    let settings = shell.more(&page, "phone", "kdeconnect-app");
    let panel = Rc::new_cyclic(|weak: &std::rc::Weak<Panel>| {
        let pressed = weak.clone();
        Panel {
            shell: shell.clone(),
            items: Items::new(&frame, &page, &above, move |id, act| {
                if let Some(panel) = pressed.upgrade() {
                    panel.press(id, act);
                }
            })
            .steady(),
            title,
            get,
            trust,
            stands: RefCell::new(settings),
            phones: RefCell::default(),
            woken: Cell::new(false),
            asked: Cell::new(false),
        }
    });
    shell.feed(
        |teller| {
            while teller.tell(read()) {
                teller.rest(EVERY);
            }
        },
        move |news| panel.show(news),
    );
}
