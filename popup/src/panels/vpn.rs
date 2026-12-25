use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use serde_json::Value;
use solanum_common::bus::Bus;
use solanum_common::bus::network::NetworkManager;
use solanum_common::look::gtk::prelude::*;
use solanum_common::look::{self, Row};
use solanum_common::status::Status;
use solanum_common::words::t;

use crate::feed::{follow, later};
use crate::files;
use crate::find::say;
use crate::items::{Act, Item, Items};
use crate::shell::{Shell, there};
use crate::tool::{json, keep, run, words};
use crate::top;

const VPN: &str = "solanum-vpn";
const EVERY: Duration = Duration::from_secs(5);
const FILES: &[&str] = &["*.conf", "*.ovpn"];

#[derive(Clone)]
struct One {
    id: String,
    name: String,
    kind: String,
    state: String,
    auto: bool,
}

type News = Result<Vec<One>, String>;

struct Panel {
    shell: Rc<Shell>,
    title: Row,
    add: Row,
    items: Rc<Items>,
    news: RefCell<Vec<One>>,
    asked: Cell<bool>,
}

fn one(value: &Value) -> One {
    let word = |key: &str| value[key].as_str().unwrap_or_default().to_string();
    One {
        id: word("id"),
        name: word("name"),
        kind: word("kind"),
        state: word("state"),
        auto: value["auto"] == true && word("kind") == "WireGuard",
    }
}

fn read() -> News {
    if !there(VPN) {
        return Err(t("VPNs need solanum-network, which isn't installed", &[]));
    }
    let found = json(VPN, &["list", "--json"])?;
    let all = found["vpns"].as_array().into_iter().flatten();
    Ok(all.map(one).collect())
}

fn item(one: &One) -> Item {
    Item {
        id: one.id.clone(),
        label: one.name.clone(),
        word: match one.state.as_str() {
            "on" => t("Connected", &[]),
            "connecting" => t("Connecting", &[]),
            _ => String::new(),
        },
        help: match one.auto {
            true => t("%s, connects by itself", &[&one.kind]),
            false => one.kind.clone(),
        },
        figure: String::new(),
        press: match one.state.as_str() {
            "on" | "connecting" => t("Disconnect", &[]),
            _ => t("Connect", &[]),
        },
        more: true,
        on: one.state == "on",
    }
}

impl Panel {
    fn show(&self, news: News) {
        let found = news.as_deref().unwrap_or_default();
        let help = match &news {
            Err(why) => why.clone(),
            Ok(found) if found.is_empty() => t("No VPN yet: add one from its file", &[]),
            Ok(_) => String::new(),
        };
        top::tell(&self.title, &help);
        self.add.set_sensitive(news.is_ok());
        let items: Vec<Item> = found.iter().map(item).collect();
        for item in items.iter().filter(|item| item.on) {
            if self.items.busy(&item.id) {
                self.items.hush(&item.id);
            }
        }
        self.items.show(&items);
        self.news.replace(found.to_vec());
        if !self.asked.replace(true) {
            let first = self.items.first();
            first.unwrap_or_else(|| self.add.clone()).grab_focus();
        }
    }

    fn press(self: &Rc<Self>, id: &str, act: Act) {
        let found = self.news.borrow().iter().find(|one| one.id == id).cloned();
        let Some(one) = found else {
            return;
        };
        if act == Act::More {
            self.open(&one);
            return;
        }
        if self.items.busy(id) {
            return;
        }
        let (verb, busy) = match one.state.as_str() {
            "on" | "connecting" => ("disconnect", t("Disconnecting", &[])),
            _ => ("connect", t("Connecting", &[])),
        };
        self.items.say(id, Status::Running, &busy);
        let (items, id) = (self.items.clone(), id.to_string());
        let args = words(&[verb, &id]);
        later(
            move || run(VPN, &args, Some(String::new())),
            move |done| match done {
                Ok(()) => items.hush(&id),
                Err(why) => items.say(&id, Status::Fail, &why),
            },
        );
    }

    fn open(self: &Rc<Self>, one: &One) {
        let (_, page) = self.shell.view("vpn", &one.name);
        if one.kind == "WireGuard" {
            let help = t("Whenever there's a network; one VPN at most", &[]);
            let auto = Row::toggle(&t("Connects by itself", &[]), one.auto).help(&help);
            let (own, id) = (auto.downgrade(), one.id.clone());
            page.add(&auto.on_change(move |value| {
                if let Some(row) = own.upgrade() {
                    let which = if value == "yes" { id.as_str() } else { "none" };
                    keep(&row, &help, VPN, words(&["auto", which]));
                }
            }));
        }
        let row = Row::button(&t("Remove this VPN", &[]), "");
        let (weak, own, one) = (self.shell.weak(), row.downgrade(), one.clone());
        page.add(&row.on_change(move |_| {
            let (Some(shell), Some(row)) = (weak.upgrade(), own.upgrade()) else {
                return;
            };
            let question = t(
                "Remove %s? You'd need its file to add it again.",
                &[&one.name],
            );
            let (window, args) = (shell.window.clone(), words(&["remove", &one.id]));
            look::choose(&window, &question, &[&t("Remove", &[])], move |answer| {
                if answer.is_some() {
                    later(
                        move || run(VPN, &args, None),
                        move |done| match done {
                            Ok(()) => {
                                shell.back();
                            }
                            Err(why) => say(&row, Some(Status::Fail), &why),
                        },
                    );
                }
            });
        }));
    }
}

fn add(shell: &Rc<Shell>) {
    let title = t("A WireGuard or an OpenVPN file", &[]);
    files::choose(shell, &title, FILES, |shell, chosen| {
        let mut args = words(&["add"]);
        args.extend(
            chosen
                .iter()
                .map(|file| file.to_string_lossy().into_owned()),
        );
        later(
            move || run(VPN, &args, Some(String::new())),
            move |done| {
                let added = t(
                    "Added. To connect it, open the menu, then Panels, then VPN",
                    &[],
                );
                files::tell(shell, &t("VPN", &[]), done.map(|()| added));
            },
        );
    });
}

pub fn build(shell: &Rc<Shell>) {
    let frame = shell.frame();
    let words = t("VPN", &[]);
    let title = top::title(&frame, &words);
    let page = frame.page("vpn", &words, "");
    let above = Shell::section(&page, "");
    let add_row = Row::button(&t("Add one from its file", &[]), "");
    let weak = shell.weak();
    let add_row = add_row.on_change(move |_| {
        if let Some(shell) = weak.upgrade() {
            add(&shell);
        }
    });
    page.add(&add_row);
    shell.more(&page, "network", "nm-connection-editor");
    let panel = Rc::new_cyclic(|weak: &std::rc::Weak<Panel>| {
        let pressed = weak.clone();
        Panel {
            shell: shell.clone(),
            title,
            add: add_row,
            items: Items::new(&frame, &page, &above, move |id, act| {
                if let Some(panel) = pressed.upgrade() {
                    panel.press(id, act);
                }
            })
            .steady(),
            news: RefCell::default(),
            asked: Cell::new(false),
        }
    });
    shell.feed(
        |teller| {
            let open = || NetworkManager::new(&Bus::system()?).watch();
            follow(&teller, EVERY, open, read);
        },
        move |news| panel.show(news),
    );
}
