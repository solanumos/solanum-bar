use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use solanum_common::bus::Bus;
use solanum_common::bus::profiles::Profiles;
use solanum_common::bus::upower::{Battery, Charge, History, Sample, Upower};
use solanum_common::config::Conf;
use solanum_common::look::gtk::prelude::*;
use solanum_common::look::{self, Frame, Page, Row, gtk};
use solanum_common::run::Limit;
use solanum_common::status::Status;
use solanum_common::words::t;
use solanum_common::{lock, paths};

use crate::feed::{follow, later};
use crate::find::{say, typed, usual};
use crate::graph::{DAY, Graph, WEEK};
use crate::shell::{SETTINGS, Shell, there};
use crate::tool::{run, said, words};
use crate::top;

const UPOWER: &str = "org.freedesktop.UPower";
const DEVICE: &str = "org.freedesktop.UPower.Device";
const EVERY: Duration = Duration::from_secs(10);
const DRAWN: Duration = Duration::from_secs(120);
const POINTS: u32 = 2000;
const LIMIT: &str = "power.limit";
const LIMITS: [&str; 3] = ["80", "90", "100"];
const ASKING: u64 = 10;
const PASSWORD: u64 = 300;
const LOW: f64 = 15.0;
const AWAKE: &str = "solanum-awake.service";
const STAYS: &str = "bar/awake";
const MODES: [(&str, &str); 3] = [
    ("power-saver", "Power saver"),
    ("balanced", "Balanced"),
    ("performance", "Performance"),
];

type Act = (&'static str, &'static str, &'static [&'static str], bool);

const ACTS: [Act; 5] = [
    ("Lock", "solanum-lock", &[], false),
    ("Sleep", "systemctl", &["suspend"], false),
    ("Log out", "swaymsg", &["exit"], true),
    ("Restart", "systemctl", &["reboot"], true),
    ("Shut down", "systemctl", &["poweroff"], true),
];

#[derive(Default)]
struct News {
    batteries: Vec<(Battery, f64)>,
    past: Option<(Duration, Vec<Vec<Sample>>)>,
    modes: Vec<String>,
    mode: String,
    slowed: Option<String>,
}

struct Shown {
    path: String,
    charge: Row,
    health: Row,
    graph: Graph,
}

struct Panel {
    frame: Frame,
    fresh: Cell<bool>,
    title: Row,
    page: Page,
    above: Row,
    shown: RefCell<Vec<Shown>>,
    mode: Row,
    modes: RefCell<Vec<String>>,
    active: RefCell<String>,
    limit: Row,
    limited: RefCell<String>,
    awake: Row,
    asking: Cell<bool>,
}

fn past(upower: &Upower, batteries: &[Battery]) -> (Duration, Vec<Vec<Sample>>) {
    let week = Conf::load("settings", "power.conf").text("graph") == Some("week");
    let span = if week { WEEK } else { DAY };
    let samples = |battery: &Battery| {
        let found = upower.history(battery, History::Charge, span, POINTS);
        found.unwrap_or_default()
    };
    (span, batteries.iter().map(samples).collect())
}

fn read(bus: Option<&Bus>, drawn: &mut Option<Instant>) -> News {
    let Some(bus) = bus else {
        return News::default();
    };
    let upower = Upower::new(bus);
    let batteries = upower.batteries().unwrap_or_default();
    let due = drawn.is_none_or(|at| at.elapsed() > DRAWN);
    let past = due.then(|| past(&upower, &batteries));
    if due {
        *drawn = Some(Instant::now());
    }
    let rate = |battery: &Battery| {
        let found = bus.property(UPOWER, &battery.path, DEVICE, "EnergyRate");
        found.unwrap_or(0.0)
    };
    let profiles = Profiles::new(bus);
    News {
        past,
        batteries: batteries
            .into_iter()
            .map(|one| (rate(&one), one))
            .map(|(rate, one)| (one, rate))
            .collect(),
        modes: profiles.list().unwrap_or_default(),
        mode: profiles.active().unwrap_or_default(),
        slowed: profiles.degraded().ok().flatten(),
    }
}

fn long(time: Duration) -> String {
    let minutes = time.as_secs().div_ceil(60);
    match (minutes / 60, minutes % 60) {
        (0, minutes) => t("%d min", &[&minutes]),
        (hours, 0) => t("%d h", &[&hours]),
        (hours, minutes) => t("%d h %d min", &[&hours, &minutes]),
    }
}

fn state(battery: &Battery, rate: f64) -> String {
    let words = match (battery.charge, battery.until_empty, battery.until_full) {
        (Charge::Discharging, Some(left), _) => t("%s left", &[&long(left)]),
        (Charge::Discharging | Charge::Empty, ..) => t("On battery", &[]),
        (Charge::Charging, _, Some(left)) => t("%s until it's full", &[&long(left)]),
        (Charge::Charging, ..) => t("Charging", &[]),
        (Charge::Full, ..) => t("Full", &[]),
        (Charge::Held, ..) => t("Held at its charge limit", &[]),
        (Charge::Unknown, ..) => t("Plugged in", &[]),
    };
    if rate < 0.1 {
        return words;
    }
    let watts = format!("{rate:.1}");
    match battery.charge {
        Charge::Charging => t("%s, charging at %s W", &[&words, &watts]),
        _ => t("%s, using %s W", &[&words, &watts]),
    }
}

fn health(battery: &Battery) -> Option<String> {
    let health = battery.health?;
    let health = format!("{}%", health.round());
    let cycles = battery.cycles.filter(|cycles| *cycles > 0);
    Some(match cycles {
        Some(cycles) => t("%s of new, %d full charges", &[&health, &cycles]),
        None => t("%s of new", &[&health]),
    })
}

fn set(
    row: &Row,
    help: &str,
    work: impl FnOnce() -> Result<(), String> + Send + 'static,
    told: impl FnOnce(bool) + 'static,
) {
    let (row, help) = (row.clone(), help.to_string());
    later(work, move |done| {
        told(done.is_ok());
        match done {
            Ok(()) => say(&row, None, &help),
            Err(why) => say(&row, Some(Status::Fail), &why),
        }
    });
}

fn mode(value: &str) -> Result<(), String> {
    let bus = Bus::system().map_err(|error| error.to_string())?;
    let done = Profiles::new(&bus).set(value);
    done.map_err(|error| error.to_string())
}

fn limit(value: &str) -> Result<(), String> {
    let output = Limit::secs(PASSWORD)
        .capture(SETTINGS, &["set", LIMIT, value])
        .map_err(|error| error.to_string())?;
    match output.ok() {
        true => Ok(()),
        false => Err(said(&output, SETTINGS)),
    }
}

fn stays() -> bool {
    paths::runtime().join(STAYS).exists()
}

fn stay(on: bool) -> Result<(), String> {
    let verb = if on { "start" } else { "stop" };
    run("systemctl", &words(&["--user", verb, AWAKE]), None)
}

fn lit() -> String {
    t("The screen stays on and doesn't lock", &[])
}

impl Panel {
    fn batteries(&self, batteries: &[(Battery, f64)]) {
        let mut shown = self.shown.borrow_mut();
        let paths: Vec<&str> = batteries.iter().map(|(one, _)| one.path.as_str()).collect();
        let before: Vec<&str> = shown.iter().map(|one| one.path.as_str()).collect();
        if before != paths {
            for one in shown.drain(..) {
                for row in [&one.charge, &one.health] {
                    if let Some(page) = row.page() {
                        page.remove(row);
                    }
                }
            }
            let mut above = self.above.clone();
            for (at, (battery, _)) in batteries.iter().enumerate() {
                let label = match batteries.len() {
                    1 => t("Battery", &[]),
                    _ => t("Battery %d", &[&(at + 1)]),
                };
                let charge = Row::note(&label, "");
                let health = Row::note(&t("Battery health", &[]), "");
                top::dress(&charge);
                charge.add_css_class("lined");
                match self.title.page() {
                    Some(page) if at == 0 => page.insert_after(&charge, &self.title),
                    _ => {
                        self.page.insert_after(&charge, &above);
                        above = charge.clone();
                    }
                }
                self.page.insert_after(&health, &above);
                above = health.clone();
                shown.push(Shown {
                    path: battery.path.clone(),
                    graph: Graph::below(&charge),
                    charge,
                    health,
                });
            }
            self.title.set_visible(batteries.is_empty());
        }
        for (one, (battery, rate)) in shown.iter().zip(batteries) {
            one.charge.set(&format!("{}%", battery.percent.round()));
            let low = battery.charge == Charge::Discharging && battery.percent < LOW;
            let words = state(battery, *rate);
            say(&one.charge, low.then_some(Status::Warn), &words);
            let found = health(battery);
            one.health.set_visible(found.is_some());
            one.health.set(&found.unwrap_or_default());
        }
        top::name(shown.first().map_or(&self.title, |one| &one.charge));
    }

    fn graphs(&self, news: &News) {
        let Some((span, past)) = &news.past else {
            return;
        };
        for (one, samples) in self.shown.borrow().iter().zip(past) {
            one.graph.draw(samples, *span);
        }
    }

    fn mark(&self) {
        let limit = match self.limit.get_visible() {
            true => self.limit.value().parse().unwrap_or(0),
            false => 0,
        };
        for one in self.shown.borrow().iter() {
            one.graph.limit(limit);
        }
    }

    fn show(&self, news: &News) {
        self.batteries(&news.batteries);
        self.graphs(news);
        self.mark();
        self.mode.set_visible(!news.modes.is_empty());
        if *self.modes.borrow() != news.modes {
            let words = MODES.map(|(value, word)| (value, t(word, &[])));
            let there = words
                .iter()
                .filter(|(value, _)| news.modes.iter().any(|mode| mode == value));
            let there: Vec<(&str, &str)> = there.map(|(a, b)| (*a, b.as_str())).collect();
            self.mode.choices(&there);
            self.modes.replace(news.modes.clone());
        }
        let before = self.active.replace(news.mode.clone());
        if before != news.mode && self.mode.has_css_class("critical") {
            say(&self.mode, None, "");
        }
        if !news.mode.is_empty() && self.mode.value() != news.mode {
            self.mode.set(&news.mode);
        }
        if self.mode.get_visible() && self.fresh.take() {
            let search = typed::<gtk::SearchEntry>(self.frame.widget());
            if search.is_none_or(|search| search.text().is_empty()) {
                self.frame.go(&self.mode);
            }
        }
        let slowed = news.slowed.as_deref().map(|why| match why {
            "lap-detected" => t("Held back while it's on your lap", &[]),
            _ => t("Held back while it's hot", &[]),
        });
        usual(&self.mode, &slowed.unwrap_or_default());
        self.wakes();
    }

    fn wakes(&self) {
        if !self.asking.get() {
            self.awake.set(if stays() { "yes" } else { "no" });
        }
    }

    fn wake(self: &Rc<Self>, on: bool) {
        if self.asking.replace(true) {
            return;
        }
        let panel = self.clone();
        set(
            &self.awake,
            &lit(),
            move || stay(on),
            move |done| {
                panel.asking.set(false);
                match done && (panel.awake.value() == "yes") != on {
                    true => panel.wake(!on),
                    false => panel.wakes(),
                }
            },
        );
    }

    fn limits(self: &Rc<Self>) {
        self.limit.set_visible(false);
        if !there(SETTINGS) {
            return;
        }
        let panel = self.clone();
        later(
            || {
                let output = Limit::secs(ASKING)
                    .capture(SETTINGS, &["get", LIMIT])
                    .ok()?;
                let now = output.text().trim().to_string();
                (output.ok() && LIMITS.contains(&now.as_str())).then_some(now)
            },
            move |now| {
                if let Some(now) = now {
                    panel.limit.set(&now);
                    panel.limited.replace(now);
                    panel.limit.set_visible(true);
                    panel.mark();
                }
            },
        );
    }
}

fn acts(shell: &Rc<Shell>, page: &Page) {
    for (label, program, args, sure) in ACTS {
        if !there(program) {
            continue;
        }
        let weak = shell.weak();
        let row = Row::button(&t(label, &[]), "");
        page.add(&row.on_change(move |_| {
            let Some(shell) = weak.upgrade() else {
                return;
            };
            let held = matches!(label, "Sleep" | "Restart" | "Shut down");
            if held && lock::holder().is_some() {
                let words = "Something is being installed, updated or restored. %s once it's done.";
                let words = t(words, &[&t(label, &[])]);
                look::choose(&shell.window, &words, &[], |_| {});
                return;
            }
            if !sure {
                shell.leave(program, args);
                return;
            }
            let question = t("%s now? Save what's open first.", &[&t(label, &[])]);
            let weak = shell.weak();
            look::choose(&shell.window, &question, &[&t(label, &[])], move |answer| {
                if let (Some(shell), Some(_)) = (weak.upgrade(), answer) {
                    shell.leave(program, args);
                }
            });
        }));
    }
}

pub fn build(shell: &Rc<Shell>) {
    let frame = shell.frame();
    let title = top::title(&frame, &t("Power", &[]));
    let page = frame.page("power", &t("Power", &[]), "");
    let above = Shell::section(&page, "");
    let choice = Row::choice(&t("Power mode", &[]), &[], "");
    choice.set_visible(false);
    page.add(&choice);
    let words_of = LIMITS.map(|limit| format!("{limit}%"));
    let limits: Vec<(&str, &str)> = LIMITS
        .iter()
        .zip(&words_of)
        .map(|(limit, word)| (*limit, word.as_str()))
        .collect();
    let most = Row::choice(&t("Stop charging at", &[]), &limits, "100");
    page.add(&most);
    let awake = Row::toggle(&t("Stay awake", &[]), stays()).help(&lit());
    page.add(&awake);
    page.heading(&t("This computer", &[]));
    acts(shell, &page);
    shell.more(&page, "power", "solanum-launcher");
    let panel = Rc::new(Panel {
        frame,
        fresh: Cell::new(true),
        title,
        page,
        above,
        shown: RefCell::default(),
        mode: choice.clone(),
        modes: RefCell::default(),
        active: RefCell::default(),
        limit: most.clone(),
        limited: RefCell::default(),
        awake: awake.clone(),
        asking: Cell::new(false),
    });
    let own = Rc::downgrade(&panel);
    choice.on_change(move |value| {
        let Some(panel) = own.upgrade() else {
            return;
        };
        let (row, asked) = (panel.mode.clone(), value.to_string());
        let value = asked.clone();
        set(
            &row,
            "",
            move || mode(&value),
            move |done| {
                let active = panel.active.borrow();
                if !done && panel.mode.value() == asked && !active.is_empty() {
                    panel.mode.set(&active);
                }
            },
        );
    });
    let own = Rc::downgrade(&panel);
    most.on_change(move |value| {
        let Some(panel) = own.upgrade() else {
            return;
        };
        panel.mark();
        let (row, asked) = (panel.limit.clone(), value.to_string());
        let value = asked.clone();
        set(
            &row,
            "",
            move || limit(&value),
            move |done| {
                if done {
                    panel.limited.replace(asked);
                } else if panel.limit.value() == asked {
                    panel.limit.set(&panel.limited.borrow());
                    panel.mark();
                }
            },
        );
    });
    let own = Rc::downgrade(&panel);
    awake.on_change(move |value| {
        if let Some(panel) = own.upgrade() {
            panel.wake(value == "yes");
        }
    });
    panel.limits();
    shell.feed(
        |teller| {
            let bus = Bus::system().ok();
            let open = || Upower::new(&Bus::system()?).watch();
            let mut drawn = None;
            follow(&teller, EVERY, open, || read(bus.as_ref(), &mut drawn));
        },
        move |news| panel.show(&news),
    );
}
