use std::cell::{Cell, RefCell};
use std::io;
use std::rc::Rc;
use std::time::Duration;

use solanum_common::bus::Bus;
use solanum_common::bus::bluez::{Adapter, Bluez, Device};
use solanum_common::look::gtk::prelude::*;
use solanum_common::look::{self, Row};
use solanum_common::status::Status;
use solanum_common::words::t;

use crate::feed::{follow, later};
use crate::find::say;
use crate::items::{Act, Item, Items};
use crate::shell::{Shell, there};
use crate::top;

const SERVICE: &str = "org.bluez";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";
const FINDABLE: &str = "Discoverable";
const ALIAS: &str = "Alias";
const SENDER: &str = "blueman-sendto";
const EVERY: Duration = Duration::from_secs(5);
const LOOK: &str = "Put the device in pairing mode first";
const LOOKING: &str = "Looking. Put the device in pairing mode";
const KINDS: [(&str, &str); 8] = [
    ("audio", "Headphones or speakers"),
    ("input-keyboard", "Keyboard"),
    ("input-mouse", "Mouse"),
    ("input-tablet", "Tablet"),
    ("input-gaming", "Controller"),
    ("phone", "Phone"),
    ("computer", "Computer"),
    ("printer", "Printer"),
];

#[derive(Clone, Default)]
struct News {
    bus: Option<Bus>,
    adapter: Option<Adapter>,
    devices: Vec<Device>,
    findable: bool,
}

struct Panel {
    shell: Rc<Shell>,
    toggle: Row,
    items: Rc<Items>,
    found: Rc<Items>,
    own: Vec<Row>,
    look: Row,
    visible: Row,
    name: Row,
    news: RefCell<News>,
    asked: Cell<bool>,
}

fn why(error: &io::Error) -> String {
    if error.kind() == io::ErrorKind::NotFound {
        return t("Bluetooth isn't running", &[]);
    }
    let said = error.to_string();
    if said.contains("rfkill") {
        let words = "Bluetooth is blocked: press the wireless key, or turn off airplane mode";
        return t(words, &[]);
    }
    match said.split_once(": ") {
        Some((name, rest)) if name.starts_with("org.") => rest.to_string(),
        _ => said,
    }
}

fn refused(name: &str, error: &io::Error) -> String {
    let said = error.to_string();
    let says = |words: &[&str]| words.iter().any(|word| said.contains(word));
    if error.kind() == io::ErrorKind::TimedOut {
        t("%s didn't answer in time", &[&name])
    } else if says(&["page-timeout", "Host is down", "connection-abort"]) {
        t("%s doesn't answer: is it on, and near?", &[&name])
    } else if says(&["Authentication", "Canceled", "Rejected"]) {
        t("%s didn't accept the pairing", &[&name])
    } else {
        why(error)
    }
}

fn read(bus: Option<&Bus>) -> News {
    let Some(bus) = bus else {
        return News::default();
    };
    let bluez = Bluez::new(bus);
    let adapter = bluez.adapters().ok().and_then(|all| all.into_iter().next());
    let findable = adapter.as_ref().is_some_and(|adapter| {
        let found = bus.property(SERVICE, &adapter.path, ADAPTER, FINDABLE);
        found.unwrap_or(false)
    });
    News {
        devices: match adapter.as_ref().filter(|adapter| adapter.powered) {
            Some(_) => bluez.devices().unwrap_or_default(),
            None => Vec::new(),
        },
        bus: Some(bus.clone()),
        adapter,
        findable,
    }
}

fn named(device: &Device) -> bool {
    device.name.replace('-', ":") != device.address && !device.name.is_empty()
}

fn kind(device: &Device) -> String {
    let found = KINDS.iter().find(|(icon, _)| device.icon.starts_with(icon));
    found.map_or(String::new(), |(_, word)| t(word, &[]))
}

fn item(device: &Device) -> Item {
    let battery = device.battery.map(|level| t("battery %s%%", &[&level]));
    let state = match (device.connected, device.paired) {
        (false, true) => Some(t("paired", &[])),
        _ => None,
    };
    let kind = Some(kind(device)).filter(|kind| !kind.is_empty());
    let parts: Vec<String> = [kind, state, battery].into_iter().flatten().collect();
    Item {
        id: device.path.clone(),
        label: device.name.clone(),
        word: match device.connected {
            true => t("Connected", &[]),
            false => String::new(),
        },
        help: parts.join(", "),
        figure: String::new(),
        press: match (device.connected, device.paired) {
            (true, _) => t("Disconnect", &[]),
            (false, true) => t("Connect", &[]),
            (false, false) => t("Pair", &[]),
        },
        more: device.paired,
        on: device.connected,
    }
}

impl Panel {
    fn words(&self, news: &News) -> String {
        let words = match news {
            News { adapter: None, .. } => "This computer has no Bluetooth adapter",
            News {
                adapter: Some(adapter),
                ..
            } if !adapter.powered => return String::new(),
            News {
                adapter: Some(adapter),
                devices,
                ..
            } if devices.iter().all(|one| !one.paired) && !adapter.discovering => {
                "No devices yet: look for new ones below"
            }
            _ => return String::new(),
        };
        t(words, &[])
    }

    fn show(&self, news: News) {
        let adapter = news.adapter.clone();
        let on = adapter.as_ref().is_some_and(|adapter| adapter.powered);
        let looking = adapter.as_ref().is_some_and(|one| one.discovering);
        top::tell(&self.toggle, &self.words(&news));
        self.toggle.set(if on { "yes" } else { "no" });
        top::works(&self.toggle, adapter.is_some());
        for row in &self.own {
            row.set_visible(on);
        }
        self.look.set(if looking { "yes" } else { "no" });
        self.visible.set(if news.findable { "yes" } else { "no" });
        if let Some(adapter) = &adapter {
            if self.name.value() != adapter.name && self.name.focus_child().is_none() {
                self.name.set(&adapter.name);
            }
        }
        if !self.look.has_css_class("critical") {
            let words = if looking { LOOKING } else { LOOK };
            say(
                &self.look,
                looking.then_some(Status::Running),
                &t(words, &[]),
            );
        }
        let (own, others): (Vec<&Device>, Vec<&Device>) =
            news.devices.iter().partition(|one| one.paired);
        let others = others.into_iter().filter(|one| looking && named(one));
        let own: Vec<Item> = own.into_iter().map(item).collect();
        let at = self.found.chosen();
        self.items.show(&own);
        if let Some(row) = at.and_then(|id| self.items.row(&id)) {
            row.grab_focus();
        }
        self.found.show(&others.map(item).collect::<Vec<_>>());
        self.news.replace(news);
        if !self.asked.replace(true) {
            let other = if on { &self.look } else { &self.toggle };
            let first = self.items.first();
            first.unwrap_or_else(|| other.clone()).grab_focus();
        }
    }

    fn device(&self, path: &str) -> Option<(Bus, Device)> {
        let news = self.news.borrow();
        let device = news.devices.iter().find(|one| one.path == path)?;
        Some((news.bus.clone()?, device.clone()))
    }

    fn press(self: &Rc<Self>, path: &str, act: Act) {
        let Some((bus, device)) = self.device(path) else {
            return;
        };
        if act == Act::More {
            self.open(&bus, &device);
            return;
        }
        let both = [self.items.clone(), self.found.clone()];
        if both.iter().any(|items| items.busy(path)) {
            return;
        }
        let busy = match (device.connected, device.paired) {
            (true, _) => t("Disconnecting", &[]),
            (false, true) => t("Connecting", &[]),
            (false, false) => t("Pairing: a code may be asked for", &[]),
        };
        for items in &both {
            items.say(path, Status::Running, &busy);
        }
        let path = path.to_string();
        later(
            move || {
                let bluez = Bluez::new(&bus);
                let done = match (device.connected, device.paired) {
                    (true, _) => bluez.disconnect(&device),
                    (false, true) => bluez.connect(&device),
                    (false, false) => bluez
                        .pair(&device)
                        .and_then(|()| bluez.trust(&device, true))
                        .and_then(|()| bluez.connect(&device)),
                };
                done.map_err(|error| refused(&device.name, &error))
            },
            move |done| {
                for items in &both {
                    match &done {
                        Ok(()) => items.hush(&path),
                        Err(why) => items.say(&path, Status::Fail, why),
                    }
                }
            },
        );
    }

    fn open(self: &Rc<Self>, bus: &Bus, device: &Device) {
        let (_, page) = self.shell.view("device", &device.name);
        let trust = Row::toggle(&t("Connects without asking", &[]), device.trusted);
        let (own, on_bus, path) = (trust.downgrade(), bus.clone(), device.path.clone());
        page.add(&trust.on_change(move |value| {
            if let Some(row) = own.upgrade() {
                let (bus, path, on) = (on_bus.clone(), path.clone(), value == "yes");
                kept(&row, "", move || {
                    bus.set(SERVICE, &path, DEVICE, "Trusted", on)
                });
            }
        }));
        let help = t("Nothing gives it its own name back", &[]);
        let name = Row::text(&t("Your name for it", &[]), &device.name).help(&help);
        let (own, on_bus, path) = (name.downgrade(), bus.clone(), device.path.clone());
        page.add(&name.on_change(move |value| {
            if let Some(row) = own.upgrade() {
                let (bus, path, name) = (on_bus.clone(), path.clone(), value.trim().to_string());
                kept(&row, &help, move || {
                    bus.set(SERVICE, &path, DEVICE, ALIAS, name)
                });
            }
        }));
        if there(SENDER) {
            let row = Row::button(&t("Send it a file", &[]), "");
            let (weak, address) = (self.shell.weak(), device.address.clone());
            page.add(&row.on_change(move |_| {
                if let Some(shell) = weak.upgrade() {
                    shell.leave(SENDER, &[&format!("--device={address}")]);
                }
            }));
        }
        let row = Row::button(&t("Forget this device", &[]), "");
        let (weak, own) = (self.shell.weak(), row.downgrade());
        let (bus, device) = (bus.clone(), device.clone());
        page.add(&row.on_change(move |_| {
            if let (Some(shell), Some(row)) = (weak.upgrade(), own.upgrade()) {
                forget(&shell, &row, &bus, &device);
            }
        }));
    }
}

fn forget(shell: &Rc<Shell>, row: &Row, bus: &Bus, device: &Device) {
    let question = t("Forget %s? You'd have to pair it again.", &[&device.name]);
    let (weak, row, bus, device) = (shell.weak(), row.clone(), bus.clone(), device.clone());
    look::choose(
        &shell.window,
        &question,
        &[&t("Forget", &[])],
        move |answer| {
            if answer.is_none() {
                return;
            }
            later(
                move || {
                    Bluez::new(&bus)
                        .forget(&device)
                        .map_err(|error| why(&error))
                },
                move |done| match (done, weak.upgrade()) {
                    (Ok(()), Some(shell)) => {
                        shell.back();
                    }
                    (Err(why), _) => say(&row, Some(Status::Fail), &why),
                    _ => {}
                },
            );
        },
    );
}

fn kept(row: &Row, help: &str, work: impl FnOnce() -> io::Result<()> + Send + 'static) {
    let (row, help) = (row.clone(), help.to_string());
    later(
        move || work().map_err(|error| why(&error)),
        move |done| match done {
            Ok(()) if row.has_css_class("critical") => say(&row, None, &help),
            Ok(()) => {}
            Err(why) => say(&row, Some(Status::Fail), &why),
        },
    );
}

type Change = fn(&Bus, &Adapter, &str) -> io::Result<()>;

fn changes(panel: &Rc<Panel>, row: &Row, help: &str, change: Change) {
    let (weak, own, help) = (Rc::downgrade(panel), row.downgrade(), help.to_string());
    row.clone().on_change(move |value| {
        let (Some(panel), Some(row)) = (weak.upgrade(), own.upgrade()) else {
            return;
        };
        let news = panel.news.borrow();
        if let (Some(bus), Some(adapter)) = (news.bus.clone(), news.adapter.clone()) {
            let value = value.to_string();
            kept(&row, &help, move || change(&bus, &adapter, &value));
        }
    });
}

pub fn build(shell: &Rc<Shell>) {
    let frame = shell.frame();
    let title = t("Bluetooth", &[]);
    let toggle = top::switch(&frame, &title, "");
    let page = frame.page("bluetooth", &title, "");
    let above = Shell::section(&page, "");
    let words = [
        LOOK,
        "Phones and computers find this one for 3 minutes",
        "What others see",
    ];
    let words = words.map(|words| t(words, &[]));
    let look = Row::toggle(&t("Look for new devices", &[]), false).help(&words[0]);
    page.add(&look);
    let new = Shell::section(&page, &t("Found", &[]));
    page.heading(&t("This computer", &[]));
    let visible = Row::toggle(&t("Visible to others", &[]), false).help(&words[1]);
    let name = Row::text(&t("Name", &[]), "").help(&words[2]);
    page.add(&visible);
    page.add(&name);
    shell.more(&page, "bluetooth", "blueman-manager");
    let panel = Rc::new_cyclic(|weak: &std::rc::Weak<Panel>| {
        let items = |above: &Row| {
            let pressed = weak.clone();
            let press = move |path: &str, act| {
                if let Some(panel) = pressed.upgrade() {
                    panel.press(path, act);
                }
            };
            Items::new(&frame, &page, above, press).steady()
        };
        Panel {
            shell: shell.clone(),
            items: items(&above),
            found: items(&new),
            toggle: toggle.clone(),
            own: vec![look.clone(), visible.clone(), name.clone()],
            look: look.clone(),
            visible: visible.clone(),
            name: name.clone(),
            news: RefCell::default(),
            asked: Cell::new(false),
        }
    });
    changes(&panel, &toggle, "", |bus, adapter, value| {
        Bluez::new(bus).power(adapter, value == "yes")
    });
    changes(&panel, &look, &words[0], |bus, adapter, value| {
        Bluez::new(bus).discover(adapter, value == "yes")
    });
    changes(&panel, &visible, &words[1], |bus, adapter, value| {
        bus.set(SERVICE, &adapter.path, ADAPTER, FINDABLE, value == "yes")
    });
    changes(&panel, &name, &words[2], |bus, adapter, value| {
        bus.set(SERVICE, &adapter.path, ADAPTER, ALIAS, value.trim())
    });
    shell.feed(
        |teller| {
            let bus = Bus::system().ok();
            let open = || Bluez::new(&Bus::system()?).watch();
            follow(&teller, EVERY, open, || read(bus.as_ref()));
        },
        move |news| panel.show(news),
    );
}
