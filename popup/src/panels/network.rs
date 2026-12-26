mod details;
mod join;

use std::cell::{Cell, RefCell};
use std::io;
use std::rc::Rc;
use std::time::{Duration, Instant};

use solanum_common::bus::Bus;
use solanum_common::bus::network::{Device, Kind, Lock, Network, NetworkManager, Saved};
use solanum_common::look::Row;
use solanum_common::look::gtk::prelude::*;
use solanum_common::status::Status;
use solanum_common::words::t;

use crate::feed::{follow, later};
use crate::find::say;
use crate::items::{Act, Item, Items};
use crate::shell::{SETTINGS, Shell, there};
use crate::top;

pub const WIFI: &str = "solanum-wifi";
const EVERY: Duration = Duration::from_secs(5);
const LOOKING: Duration = Duration::from_secs(15);
const SCAN: Duration = Duration::from_secs(10);
const SERVICE: &str = "org.freedesktop.NetworkManager";
const DEVICE: &str = "org.freedesktop.NetworkManager.Device";
const UNPLUGGED: u32 = 20;
const WIRELESS: &str = "802-11-wireless";
const CABLE: &str = "802-3-ethernet";

#[derive(Clone, Default)]
struct News {
    there: bool,
    on: bool,
    wifi: Option<Device>,
    cables: Vec<Device>,
    empty: Vec<String>,
    networks: Vec<Network>,
    saved: Vec<Saved>,
}

pub struct Panel {
    shell: Rc<Shell>,
    toggle: Row,
    air: Rc<Items>,
    hidden: Row,
    missing: Row,
    since: Cell<Option<Instant>>,
    cables: Rc<Items>,
    news: RefCell<News>,
    order: RefCell<Vec<String>>,
    asked: Cell<bool>,
    waiting: Cell<bool>,
    stopped: RefCell<Option<String>>,
}

fn why(error: &io::Error) -> String {
    let said = error.to_string();
    let bus = said
        .split_once(": ")
        .filter(|(name, _)| name.starts_with("org."));
    match (bus, error.kind()) {
        (None, _) => said,
        (_, io::ErrorKind::NotFound) => t("NetworkManager isn't running", &[]),
        (_, io::ErrorKind::PermissionDenied) => {
            t("NetworkManager didn't allow it, so nothing changed", &[])
        }
        (Some((_, words)), _) => t("NetworkManager refused: %s", &[&words]),
    }
}

pub fn manager(work: impl FnOnce(NetworkManager) -> io::Result<()>) -> Result<(), String> {
    let bus = Bus::system().map_err(|error| why(&error))?;
    work(NetworkManager::new(&bus.asking())).map_err(|error| why(&error))
}

fn read(bus: Option<&Bus>, scanned: &mut Option<Instant>) -> News {
    let Some(nm) = bus.map(NetworkManager::new) else {
        return News::default();
    };
    let Ok(devices) = nm.devices() else {
        return News::default();
    };
    let on = nm.wifi().unwrap_or(false);
    let wifi = devices.iter().find(|one| one.kind == Kind::Wifi).cloned();
    let networks = wifi.as_ref().filter(|_| on).map(|wifi| {
        if scanned.is_none_or(|at| at.elapsed() > SCAN) {
            let _ = nm.scan(wifi);
            *scanned = Some(Instant::now());
        }
        nm.networks(wifi).unwrap_or_default()
    });
    let wired = |one: &Device| one.kind == Kind::Wired;
    let cables: Vec<Device> = devices.into_iter().filter(wired).collect();
    let unplugged = |one: &&Device| {
        let state = bus.and_then(|bus| bus.property(SERVICE, &one.path, DEVICE, "State").ok());
        state == Some(UNPLUGGED)
    };
    let empty = cables.iter().filter(unplugged);
    News {
        there: true,
        on,
        wifi,
        empty: empty.map(|one| one.name.clone()).collect(),
        cables,
        networks: networks.unwrap_or_default(),
        saved: nm.saved().unwrap_or_default(),
    }
}

fn safety(lock: Lock) -> &'static str {
    match lock {
        Lock::Open => "No password",
        Lock::Password | Lock::Wpa3 => "Needs a password",
        Lock::Enterprise => "Needs a username",
        Lock::Old => "Easily broken (WEP)",
    }
}

impl News {
    fn saved(&self, ssid: &str) -> Option<&Saved> {
        let ours = |one: &&Saved| one.kind == WIRELESS && one.ssid == ssid;
        self.saved.iter().find(ours)
    }

    fn profile(&self, port: &str) -> Option<String> {
        let device = self.cables.iter().find(|one| one.name == port)?;
        let ours = |one: &&Saved| one.kind == CABLE && one.id == device.connection;
        self.saved.iter().find(ours).map(|one| one.uuid.clone())
    }

    fn lost(&self) -> bool {
        self.there && self.wifi.is_none() && !self.cables.iter().any(|one| one.connected)
    }

    fn network(&self, ssid: &str) -> Option<&Network> {
        self.networks.iter().find(|one| one.ssid == ssid)
    }

    fn item(&self, one: &Network) -> Item {
        let saved = self.saved(&one.ssid).is_some();
        let on = one.active && self.wifi.as_ref().is_some_and(|wifi| wifi.connected);
        let (press, words) = match (one.active, saved, one.lock) {
            (true, ..) => ("Disconnect", ""),
            (false, true, _) => ("Connect", "Saved"),
            (false, false, Lock::Enterprise) => ("Sign in", safety(one.lock)),
            (false, false, Lock::Old) => ("Set up", safety(one.lock)),
            (false, false, _) => ("Join", safety(one.lock)),
        };
        Item {
            id: one.ssid.clone(),
            label: one.ssid.clone(),
            word: match (on, one.active) {
                (true, _) => t("Connected", &[]),
                (false, true) => t("Connecting", &[]),
                (false, false) => String::new(),
            },
            help: match one.active {
                true => t("Signal %d%%", &[&one.strength]),
                false => t(words, &[]),
            },
            figure: match one.active {
                true => String::new(),
                false => format!("{}%", one.strength),
            },
            press: t(press, &[]),
            more: true,
            on,
        }
    }

    fn cable(&self, at: usize, one: &Device) -> Item {
        let empty = self.empty.contains(&one.name);
        Item {
            id: one.name.clone(),
            label: match self.cables.len() {
                1 => t("Cable", &[]),
                _ => t("Cable %d", &[&(at + 1)]),
            },
            word: match (one.connected, one.connection.is_empty()) {
                (true, _) => t("Connected", &[]),
                (false, false) => t("Connecting", &[]),
                (false, true) => String::new(),
            },
            help: match (one.connected, one.connection.is_empty()) {
                _ if empty => t("No cable plugged in", &[]),
                (false, true) => t("Not connected", &[]),
                _ => String::new(),
            },
            figure: String::new(),
            press: match one.connected {
                _ if empty => String::new(),
                true => t("Disconnect", &[]),
                false => t("Connect", &[]),
            },
            more: !empty && there(WIFI) && (self.cables.len() == 1 || !one.connection.is_empty()),
            on: one.connected,
        }
    }
}

impl Panel {
    fn words(&self, news: &News) -> String {
        let words = match news {
            News { there: false, .. } => "NetworkManager isn't running",
            _ if news.lost() => {
                "This computer's Wi-Fi wasn't found. A cable works, and so does a phone that shares its internet by USB"
            }
            News {
                on: true,
                wifi: Some(_),
                networks,
                ..
            } if networks.is_empty() => match self.looks() {
                true => "Looking for networks",
                false => "No networks in range",
            },
            _ => return String::new(),
        };
        t(words, &[])
    }

    fn looks(&self) -> bool {
        let since = self.since.get();
        since.is_none_or(|since| since.elapsed() < LOOKING)
    }

    fn show(&self, news: News) {
        let looking = news.on && news.wifi.is_some() && news.networks.is_empty();
        let since = self.since.get().unwrap_or_else(Instant::now);
        self.since.set(looking.then_some(since));
        if !self.toggle.has_css_class("critical") {
            let busy = looking && self.looks();
            self.toggle.status(busy.then_some(Status::Running));
        }
        let lost = news.lost() && there(SETTINGS);
        self.missing.set_visible(lost);
        top::tell(&self.toggle, &self.words(&news));
        self.toggle.set(if news.on { "yes" } else { "no" });
        top::works(&self.toggle, news.wifi.is_some());
        self.hidden
            .set_visible(news.on && news.wifi.is_some() && there(WIFI));
        let mut order = self.order.borrow_mut();
        let fresh = news.networks.iter().map(|one| one.ssid.clone());
        for ssid in fresh.collect::<Vec<_>>() {
            if !order.contains(&ssid) {
                order.push(ssid);
            }
        }
        let mut shown: Vec<&Network> = news.networks.iter().collect();
        shown.sort_by_key(|one| {
            let at = order.iter().position(|ssid| *ssid == one.ssid);
            (!one.active, news.saved(&one.ssid).is_none(), at)
        });
        let items: Vec<Item> = shown.into_iter().map(|one| news.item(one)).collect();
        for item in items.iter().filter(|item| item.on) {
            if self.air.busy(&item.id) {
                self.air.hush(&item.id);
            }
        }
        self.air.show(&items);
        let cables = news.cables.iter().enumerate();
        let cables: Vec<Item> = cables.map(|(at, one)| news.cable(at, one)).collect();
        self.cables.show(&cables);
        drop(order);
        self.news.replace(news);
        let (new, waited) = (!self.asked.replace(true), self.waiting.replace(looking));
        if new || (waited && !looking && self.toggle.has_focus()) {
            let missing = Some(self.missing.clone()).filter(|_| lost);
            let first = self.air.first().or(missing);
            first.unwrap_or_else(|| self.toggle.clone()).grab_focus();
        }
    }

    pub fn act(
        self: &Rc<Self>,
        id: &str,
        busy: &str,
        work: impl FnOnce(NetworkManager) -> io::Result<()> + Send + 'static,
    ) {
        self.air.say(id, Status::Running, busy);
        let (panel, id) = (self.clone(), id.to_string());
        later(
            move || manager(work),
            move |done| match done {
                Ok(()) => panel.air.hush(&id),
                Err(_) if *panel.stopped.borrow() == Some(id.clone()) => panel.air.hush(&id),
                Err(why) => panel.air.say(&id, Status::Fail, &why),
            },
        );
    }

    fn press(self: &Rc<Self>, ssid: &str, act: Act) {
        if act == Act::More {
            details::open(self, ssid);
            return;
        }
        let news = self.news.borrow().clone();
        let (Some(device), Some(network)) = (news.wifi.clone(), news.network(ssid)) else {
            return;
        };
        let trying = network.active && !device.connected;
        if self.air.busy(ssid) && !trying {
            return;
        }
        self.stopped.replace(trying.then(|| ssid.to_string()));
        if network.active {
            let words = t("Disconnecting", &[]);
            self.act(ssid, &words, move |nm| nm.disconnect(&device));
            return;
        }
        if let Some(saved) = news.saved(ssid).cloned() {
            let words = t("Connecting", &[]);
            self.act(ssid, &words, move |nm| nm.connect(&saved, &device));
            return;
        }
        join::join(self, &device, network);
    }

    fn wire(self: &Rc<Self>, name: &str, act: Act) {
        let news = self.news.borrow().clone();
        let Some(device) = news.cables.iter().find(|one| one.name == name).cloned() else {
            return;
        };
        if act == Act::More {
            details::cable(self, name);
            return;
        }
        let saved = news.saved.iter().find(|one| one.kind == CABLE).cloned();
        let saved = saved.map(|saved| Saved {
            path: "/".to_string(),
            ..saved
        });
        let (cables, name) = (self.cables.clone(), name.to_string());
        let word = match device.connected {
            true => t("Disconnecting", &[]),
            false => t("Connecting", &[]),
        };
        cables.say(&name, Status::Running, &word);
        later(
            move || {
                manager(|nm| match (device.connected, saved) {
                    (true, _) => nm.disconnect(&device),
                    (false, Some(saved)) => nm.connect(&saved, &device),
                    (false, None) => Err(io::Error::other(t("No cable is set up", &[]))),
                })
            },
            move |done| match done {
                Ok(()) => cables.hush(&name),
                Err(why) => cables.say(&name, Status::Fail, &why),
            },
        );
    }
}

fn switch(value: &str, row: &Row) {
    let (on, row) = (value == "yes", row.clone());
    later(
        move || manager(|nm| nm.set_wifi(on)),
        move |done| match done {
            Ok(()) => row.status(None),
            Err(why) => {
                row.set(if on { "no" } else { "yes" });
                say(&row, Some(Status::Fail), &why);
            }
        },
    );
}

pub fn build(shell: &Rc<Shell>) {
    let frame = shell.frame();
    let title = t("Network", &[]);
    let toggle = top::switch(&frame, &title, &t("Wi-Fi", &[]));
    let page = frame.page("network", &title, "");
    let above = Shell::section(&page, "");
    let own = toggle.downgrade();
    let toggle = toggle.on_change(move |value| {
        if let Some(row) = own.upgrade() {
            switch(value, &row);
        }
    });
    let hidden = Row::button(&t("Join a hidden network", &[]), "");
    page.add(&hidden);
    let missing = Row::button(&t("See what's missing", &[]), "");
    missing.set_visible(false);
    page.add(&missing);
    let wired = Shell::section(&page, &t("Wired", &[]));
    let settings = shell.more(&page, "network", "nm-connection-editor");
    let check = Row::button(&t("Check the connection", &[]), "");
    check.set_visible(there(WIFI));
    page.insert_before(&check, &settings);
    let panel = Rc::new_cyclic(|weak: &std::rc::Weak<Panel>| {
        let (pressed, wire) = (weak.clone(), weak.clone());
        Panel {
            shell: shell.clone(),
            air: Items::new(&frame, &page, &above, move |id, act| {
                if let Some(panel) = pressed.upgrade() {
                    panel.press(id, act);
                }
            })
            .steady(),
            cables: Items::new(&frame, &page, &wired, move |id, act| {
                if let Some(panel) = wire.upgrade() {
                    panel.wire(id, act);
                }
            })
            .steady(),
            toggle,
            hidden: hidden.clone(),
            missing: missing.clone(),
            since: Cell::new(None),
            news: RefCell::default(),
            order: RefCell::default(),
            asked: Cell::new(false),
            waiting: Cell::new(false),
            stopped: RefCell::default(),
        }
    });
    let weak = Rc::downgrade(&panel);
    hidden.on_change(move |_| {
        if let Some(panel) = weak.upgrade() {
            join::hidden(&panel);
        }
    });
    let weak = shell.weak();
    missing.on_change(move |_| {
        if let Some(shell) = weak.upgrade() {
            shell.leave(SETTINGS, &["open", "hardware"]);
        }
    });
    let weak = shell.weak();
    check.on_change(move |_| {
        if let Some(shell) = weak.upgrade() {
            details::check(&shell);
        }
    });
    shell.feed(
        |teller| {
            let bus = Bus::system().ok();
            let mut scanned = None;
            let open = || NetworkManager::new(&Bus::system()?).watch();
            follow(&teller, EVERY, open, || read(bus.as_ref(), &mut scanned));
        },
        move |news| panel.show(news),
    );
}
