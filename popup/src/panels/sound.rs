use std::cell::RefCell;
use std::rc::Rc;

use solanum_common::look::gtk::prelude::*;
use solanum_common::look::{Frame, Page, Row};
use solanum_common::status::Status;
use solanum_common::words::t;

use crate::feed::{feed, later};
use crate::find::say;
use crate::items::{Item, Items, more};
use crate::level::Level;
use crate::pulse::{self, App, Card, Device, Sound, Way, lean};
use crate::shell::Shell;

struct Side {
    way: Way,
    volume: Rc<Level>,
    mute: Row,
    balance: Option<Rc<Level>>,
    devices: Rc<Items>,
    loud: Rc<RefCell<u32>>,
    leaning: Rc<RefCell<i32>>,
}

struct Playing {
    app: App,
    level: Rc<Level>,
}

struct Panel {
    shell: Rc<Shell>,
    frame: Frame,
    out: Side,
    into: Side,
    page: Page,
    playing: Row,
    apps: RefCell<Vec<Playing>>,
    modes: Row,
    cards: RefCell<Vec<(Card, Row)>>,
    heard: Rc<RefCell<Sound>>,
}

fn words(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|part| part.to_string()).collect()
}

fn run(row: &Row, args: Vec<String>) {
    let row = row.clone();
    later(
        move || pulse::set(&args),
        move |done| {
            let failed = done.as_ref().err();
            let words = failed.map_or("", String::as_str);
            say(&row, failed.map(|_| Status::Fail), words);
        },
    );
}

fn yes(on: bool) -> &'static str {
    if on { "yes" } else { "no" }
}

fn device(one: &Device) -> Item {
    let mut press = t("Use", &[]);
    let mut word = String::new();
    if one.used {
        press = String::new();
        word = t("In use", &[]);
    }
    Item {
        id: one.name.clone(),
        label: one.label.clone(),
        word,
        help: one.port.clone(),
        press,
        more: false,
    }
}

fn percent(label: &str) -> Row {
    Row::slider(label, 0.0, 100.0, 5.0, 0.0).unit("%")
}

impl Side {
    fn new(frame: &Frame, page: &Page, way: Way) -> Side {
        let (loud, leaning) = (Rc::new(RefCell::new(0)), Rc::new(RefCell::new(0)));
        let lean_now = leaning.clone();
        let volume = Level::new(percent(&t("Volume", &[])), move |value| {
            let value = value.unsigned_abs();
            let sides = match *lean_now.borrow() {
                0 => vec![format!("{value}%")],
                balance => lean(value, balance).to_vec(),
            };
            [words(&[&way.verb("volume"), way.usual()]), sides].concat()
        });
        page.add(&volume.row);
        let mute = Row::toggle(&t("Mute", &[]), false);
        let own = mute.downgrade();
        let mute = mute.on_change(move |value| {
            if let Some(row) = own.upgrade() {
                let on = if value == "yes" { "1" } else { "0" };
                run(&row, words(&[&way.verb("mute"), way.usual(), on]));
            }
        });
        page.add(&mute);
        let balance = (way == Way::Out).then(|| {
            let now = loud.clone();
            let row = Row::slider(&t("Balance", &[]), -100.0, 100.0, 10.0, 0.0);
            let row = row.help(&t("Left to right", &[]));
            let level = Level::new(row, move |value| {
                let sides = lean(*now.borrow(), value).to_vec();
                [words(&[&way.verb("volume"), way.usual()]), sides].concat()
            });
            page.add(&level.row);
            level
        });
        let above = balance.as_ref().map_or(&mute, |level| &level.row);
        let devices = Items::new(frame, page, above, move |name, _| {
            let args = words(&[&way.verb("default"), name]);
            later(move || pulse::set(&args), |_| {});
        });
        Side {
            way,
            volume,
            mute,
            balance,
            devices,
            loud,
            leaning,
        }
    }

    fn show(&self, devices: &[Device]) {
        let used = devices.iter().find(|one| one.used);
        for row in [&self.volume.row, &self.mute] {
            row.set_visible(used.is_some());
        }
        let balance = used.and_then(Device::balance);
        if let Some(level) = &self.balance {
            level.row.set_visible(balance.is_some());
            level.show(balance.unwrap_or(0));
        }
        self.leaning.replace(balance.unwrap_or(0));
        if let Some(used) = used {
            self.loud.replace(used.percent());
            self.volume
                .show(i32::try_from(used.percent()).unwrap_or(100));
            self.mute.set(yes(used.muted));
        }
        let shown: Vec<Item> = devices.iter().map(device).collect();
        match (devices.is_empty(), self.way) {
            (true, Way::Out) => self.nothing(&t("There are no speakers", &[])),
            (true, Way::In) => self.nothing(&t("There's no microphone", &[])),
            _ => self.devices.show(&shown),
        }
    }

    fn nothing(&self, words: &str) {
        self.devices.show(&[Item {
            label: words.to_string(),
            ..Item::default()
        }]);
    }
}

impl Panel {
    fn app(self: &Rc<Self>, app: &App) -> Playing {
        let index = app.index.to_string();
        let own = index.clone();
        let level = Level::new(percent(&app.name), move |value| {
            words(&["set-sink-input-volume", &own, &format!("{value}%")])
        });
        let weak = Rc::downgrade(self);
        let number = app.index;
        more(&self.frame, &level.row, &t("keep", &[]), move || {
            if let Some(panel) = weak.upgrade() {
                panel.open(number);
            }
        });
        let app = app.clone();
        Playing { app, level }
    }

    fn open(self: &Rc<Self>, index: u64) {
        let heard = self.heard.borrow();
        let Some(app) = heard.apps.iter().find(|app| app.index == index) else {
            return;
        };
        let (_, page) = self.shell.view("app", &app.name);
        let number = index.to_string();
        let mute = Row::toggle(&t("Mute", &[]), app.muted);
        let (own, input) = (mute.downgrade(), number.clone());
        page.add(&mute.on_change(move |value| {
            if let Some(row) = own.upgrade() {
                let on = if value == "yes" { "1" } else { "0" };
                run(&row, words(&["set-sink-input-mute", &input, on]));
            }
        }));
        let outputs = heard.outputs.iter();
        let choices: Vec<(&str, &str)> = outputs
            .map(|one| (one.name.as_str(), one.label.as_str()))
            .collect();
        let mut now = heard.outputs.iter();
        let now = now.find(|one| one.index == app.device);
        let now = now.map_or("", |one| one.name.as_str());
        let place = Row::choice(&t("Plays on", &[]), &choices, now);
        let own = place.downgrade();
        page.add(&place.on_change(move |name| {
            if let Some(row) = own.upgrade() {
                run(&row, words(&["move-sink-input", &number, name]));
            }
        }));
    }

    fn show_apps(self: &Rc<Self>, apps: &[App]) {
        let mut before = self.apps.take();
        let mut after = Vec::new();
        let mut above = self.playing.clone();
        for app in apps {
            let same = |one: &Playing| one.app.index == app.index && one.app.name == app.name;
            let mut one = match before.iter().position(same) {
                Some(at) => before.remove(at),
                None => {
                    let one = self.app(app);
                    self.page.insert_after(&one.level.row, &above);
                    one
                }
            };
            above = one.level.row.clone();
            one.app = app.clone();
            one.level.show(i32::try_from(app.percent).unwrap_or(100));
            let word = if app.muted {
                t("muted", &[])
            } else {
                String::new()
            };
            one.level.row.clone().whose(&word);
            after.push(one);
        }
        for one in before {
            self.page.remove(&one.level.row);
        }
        self.apps.replace(after);
    }

    fn show_cards(&self, cards: &[Card]) {
        let cards: Vec<&Card> = cards.iter().filter(|card| card.modes.len() > 1).collect();
        let mut kept = self.cards.borrow_mut();
        let same = |(old, _): &(Card, Row), new: &&Card| {
            old.name == new.name && old.label == new.label && old.modes == new.modes
        };
        let fits = kept.len() == cards.len() && kept.iter().zip(&cards).all(|(a, b)| same(a, b));
        if !fits {
            for (_, row) in kept.drain(..) {
                self.page.remove(&row);
            }
            let mut above = self.modes.clone();
            for card in &cards {
                let modes = card.modes.iter();
                let modes: Vec<(&str, &str)> =
                    modes.map(|(a, b)| (a.as_str(), b.as_str())).collect();
                let row = Row::choice(&card.label, &modes, &card.mode);
                let (own, name) = (row.downgrade(), card.name.clone());
                let row = row.on_change(move |mode| {
                    if let Some(row) = own.upgrade() {
                        run(&row, words(&["set-card-profile", &name, mode]));
                    }
                });
                self.page.insert_after(&row, &above);
                above = row.clone();
                kept.push(((*card).clone(), row));
            }
        }
        for ((old, row), new) in kept.iter_mut().zip(&cards) {
            if row.value() != new.mode {
                row.set(&new.mode);
            }
            *old = (*new).clone();
        }
    }

    fn show(self: &Rc<Self>, sound: Result<Sound, String>) {
        let sound = match sound {
            Ok(sound) => sound,
            Err(why) => {
                self.out.show(&[]);
                self.out.nothing(&why);
                self.into.show(&[]);
                self.show_apps(&[]);
                return;
            }
        };
        self.out.show(&sound.outputs);
        self.into.show(&sound.inputs);
        self.show_apps(&sound.apps);
        self.show_cards(&sound.cards);
        self.heard.replace(sound);
    }
}

pub fn build(shell: &Rc<Shell>) {
    let frame = shell.frame();
    let page = frame.page("sound", &t("Sound", &[]), "");
    let out = Side::new(&frame, &page, Way::Out);
    let playing = Shell::section(&page, &t("Apps", &[]));
    page.heading(&t("Microphone", &[]));
    let into = Side::new(&frame, &page, Way::In);
    let modes = Shell::section(&page, &t("Device modes", &[]));
    page.heading(&t("More", &[]));
    shell.more(&page, "sound", "pavucontrol");
    let panel = Rc::new(Panel {
        shell: shell.clone(),
        frame,
        out,
        into,
        page,
        playing,
        apps: RefCell::default(),
        modes,
        cards: RefCell::default(),
        heard: Rc::default(),
    });
    feed(
        |teller| pulse::follow(&teller),
        move |sound| panel.show(sound),
    );
}
