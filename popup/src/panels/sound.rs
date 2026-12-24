use std::cell::{Cell, RefCell};
use std::rc::Rc;

use solanum_common::look::gtk;
use solanum_common::look::gtk::prelude::*;
use solanum_common::look::{Frame, Page, Row};
use solanum_common::words::t;

use crate::items::more;
use crate::level::Level;
use crate::pulse::{self, App, Card, Device, PROGRAM, Sound, Way, leant};
use crate::shell::Shell;
use crate::tool::{keep, words};
use crate::top;

struct Side {
    volume: Rc<Level>,
    mute: Row,
    place: Row,
    known: RefCell<Vec<(String, String)>>,
    none: Row,
    loud: Rc<Cell<u32>>,
    leaning: Rc<Cell<i32>>,
    used: RefCell<String>,
}

struct Behind {
    title: Row,
    page: Page,
    balance: Rc<Level>,
    modes: Row,
    cards: RefCell<Vec<(Card, Row)>>,
}

struct Playing {
    app: App,
    level: Rc<Level>,
}

struct Panel {
    shell: Rc<Shell>,
    frame: Frame,
    title: Row,
    out: Side,
    into: Side,
    page: Page,
    playing: Row,
    apps: RefCell<Vec<Playing>>,
    behind: RefCell<Option<Behind>>,
    heard: RefCell<Sound>,
}

fn run(row: &Row, args: Vec<String>) {
    keep(row, "", PROGRAM, args);
}

fn yes(on: bool) -> &'static str {
    if on { "yes" } else { "no" }
}

fn percent(label: &str) -> Row {
    Row::slider(label, 0.0, 100.0, 5.0, 0.0).unit("%")
}

impl Side {
    fn new(page: &Page, way: Way) -> Side {
        let (loud, leaning) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        let lean_now = leaning.clone();
        let volume = Level::new(percent(&t("Volume", &[])), PROGRAM, move |value| {
            let value = value.unsigned_abs();
            let sides = match lean_now.get() {
                0 => vec![format!("{value}%")],
                balance => leant(value, balance),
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
        let (label, none) = match way {
            Way::Out => ("Output", "There are no speakers"),
            Way::In => ("Input", "There's no microphone"),
        };
        let place = Row::choice(&t(label, &[]), &[], "");
        let own = place.downgrade();
        let place = place.on_change(move |name| {
            if let Some(row) = own.upgrade() {
                run(&row, words(&[&way.verb("default"), name]));
            }
        });
        page.add(&place);
        let none = Row::note(&t(none, &[]), "");
        none.set_visible(false);
        page.add(&none);
        Side {
            volume,
            mute,
            place,
            known: RefCell::default(),
            none,
            loud,
            leaning,
            used: RefCell::default(),
        }
    }

    fn show(&self, devices: &[Device]) {
        let used = devices.iter().find(|one| one.used);
        for row in [&self.volume.row, &self.mute] {
            row.set_visible(used.is_some());
        }
        if let Some(used) = used {
            let known = self.used.replace(used.name.clone()) == used.name;
            self.leaning.set(match known {
                true => used.leaning(self.leaning.get()),
                false => used.balance().unwrap_or(0),
            });
            self.loud.set(used.percent());
            self.volume
                .show(i32::try_from(used.percent()).unwrap_or(100));
            self.mute.set(yes(used.muted));
        }
        self.places(devices);
    }

    fn places(&self, devices: &[Device]) {
        let known: Vec<(String, String)> = devices
            .iter()
            .map(|one| (one.name.clone(), one.label.clone()))
            .collect();
        if *self.known.borrow() != known {
            let pairs: Vec<(&str, &str)> = known
                .iter()
                .map(|(name, label)| (name.as_str(), label.as_str()))
                .collect();
            self.place.choices(&pairs);
            self.known.replace(known);
        }
        if let Some(used) = devices.iter().find(|one| one.used) {
            if self.place.value() != used.name {
                self.place.set(&used.name);
            }
        }
        self.place.set_visible(!devices.is_empty());
        self.none.set_visible(devices.is_empty());
    }
}

impl Behind {
    fn show(&self, sound: &Sound, leaning: i32) {
        let used = sound.outputs.iter().find(|one| one.used);
        let about = used.map_or(String::new(), |one| match one.port.as_str() {
            "" => one.label.clone(),
            port => t("%s, %s", &[&one.label, &port]),
        });
        self.title.clone().help(&about);
        let balance = used.and_then(Device::balance);
        self.balance.row.set_visible(balance.is_some());
        self.balance.show(leaning);
        self.show_cards(&sound.cards);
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
}

impl Panel {
    fn app(&self, app: &App) -> Playing {
        let index = app.index.to_string();
        let level = Level::new(percent(&app.name), PROGRAM, move |value| {
            words(&["set-sink-input-volume", &index, &format!("{value}%")])
        });
        let said = [t("change", &[]), t("more", &[])];
        let pairs = [("Left Right", said[0].as_str()), ("Enter", &said[1])];
        self.frame.hints(&level.row, &pairs);
        let app = app.clone();
        Playing { app, level }
    }

    fn chosen(&self, row: &gtk::ListBoxRow) {
        let apps = self.apps.borrow();
        let app = apps.iter().find(|one| one.level.row == *row);
        let index = app.map(|one| one.app.index);
        drop(apps);
        if let Some(index) = index {
            self.open(index);
        }
    }

    fn output(&self) {
        let (title, page) = self.shell.view("output", &t("Output", &[]));
        let row = Row::slider(&t("Balance", &[]), -100.0, 100.0, 10.0, 0.0);
        let row = row.help(&t("Left to right", &[]));
        let (now, leaning) = (self.out.loud.clone(), self.out.leaning.clone());
        let balance = Level::new(row, PROGRAM, move |value| {
            leaning.set(value);
            let sides = leant(now.get(), value);
            [words(&[&Way::Out.verb("volume"), Way::Out.usual()]), sides].concat()
        });
        page.add(&balance.row);
        let modes = Shell::section(&page, &t("Device modes", &[]));
        let behind = Behind {
            title,
            page,
            balance,
            modes,
            cards: RefCell::default(),
        };
        behind.show(&self.heard.borrow(), self.out.leaning.get());
        self.behind.replace(Some(behind));
    }

    fn open(&self, index: u64) {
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

    fn show_apps(&self, apps: &[App]) {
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
                t("Muted", &[])
            } else {
                String::new()
            };
            one.level.row.clone().help(&word);
            after.push(one);
        }
        for one in before {
            self.page.remove(&one.level.row);
        }
        self.apps.replace(after);
    }

    fn show(&self, sound: Result<Sound, String>) {
        let (sound, why) = match sound {
            Ok(sound) => (sound, String::new()),
            Err(why) => (Sound::default(), why),
        };
        top::tell(&self.title, &why);
        self.out.show(&sound.outputs);
        self.into.show(&sound.inputs);
        if !why.is_empty() {
            self.out.none.set_visible(false);
            self.into.none.set_visible(false);
        }
        self.show_apps(&sound.apps);
        let mut behind = self.behind.borrow_mut();
        match behind.as_ref().filter(|one| one.title.root().is_some()) {
            Some(behind) => behind.show(&sound, self.out.leaning.get()),
            None => *behind = None,
        }
        self.heard.replace(sound);
    }
}

pub fn build(shell: &Rc<Shell>) {
    let frame = shell.frame();
    let words = t("Sound", &[]);
    let title = top::title(&frame, &words);
    let page = frame.page("sound", &words, "");
    let out = Side::new(&page, Way::Out);
    let playing = Shell::section(&page, &t("Apps", &[]));
    page.heading(&t("Microphone", &[]));
    let into = Side::new(&page, Way::In);
    shell.more(&page, "sound", "pavucontrol");
    let list = playing.parent().and_downcast::<gtk::ListBox>();
    let panel = Rc::new(Panel {
        shell: shell.clone(),
        frame,
        title,
        out,
        into,
        page,
        playing,
        apps: RefCell::default(),
        behind: RefCell::default(),
        heard: RefCell::default(),
    });
    let weak = Rc::downgrade(&panel);
    if let Some(list) = list {
        list.connect_row_activated(move |_, row| {
            if let Some(panel) = weak.upgrade() {
                panel.chosen(row);
            }
        });
    }
    let weak = Rc::downgrade(&panel);
    let said = [t("change", &[]), t("choose", &[])];
    let own = [("Left Right", said[0].as_str()), ("Enter", &said[1])];
    more(&panel.frame, &panel.out.place, &own, move || {
        if let Some(panel) = weak.upgrade() {
            panel.output();
        }
    });
    shell.feed(
        |teller| pulse::follow(&teller),
        move |sound| panel.show(sound),
    );
}
