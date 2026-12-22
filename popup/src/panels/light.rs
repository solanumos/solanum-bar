use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::thread;
use std::time::Duration;

use solanum_common::look::gtk::prelude::*;
use solanum_common::look::{Page, Row};
use solanum_common::run::Limit;
use solanum_common::words::t;

use crate::feed::feed;
use crate::level::Level;
use crate::shell::{SETTINGS, Shell, there};
use crate::tool::{keep, words};
use crate::top;

const PROGRAM: &str = "brightnessctl";
const SCREEN: &[&str] = &["-c", "backlight"];
const KEYS: &[&str] = &["-c", "leds", "-d", "*::kbd_backlight"];
const NIGHT: &str = "display.night";
const ASKING: u64 = 5;
const EVERY: Duration = Duration::from_secs(1);
const STEP: f64 = 5.0;
const LEVELS: u64 = 4;
const QUARTERS: [u64; 5] = [0, 25, 50, 75, 100];

#[derive(Clone, Copy, PartialEq, Eq)]
struct Light {
    now: u64,
    most: u64,
}

struct News {
    screen: Option<Light>,
    keys: Option<Light>,
    night: Option<bool>,
}

struct Panel {
    page: Page,
    title: Row,
    screen: RefCell<Option<Rc<Level>>>,
    keys: RefCell<Option<Row>>,
    night: Row,
    asked: Cell<bool>,
}

fn light(device: &[&str]) -> Option<Light> {
    let args = [&["-m"], device].concat();
    let output = Limit::secs(ASKING).capture(PROGRAM, &args).ok()?;
    let text = output.text();
    let fields: Vec<&str> = text.lines().next()?.split(',').collect();
    let [_, _, now, _, most] = fields.as_slice() else {
        return None;
    };
    let (now, most) = (now.parse().ok()?, most.parse().ok()?);
    (output.ok() && most > 0).then_some(Light { now, most })
}

impl Light {
    fn percent(self) -> u64 {
        (self.now * 100 + self.most / 2) / self.most
    }

    fn steps(self) -> Vec<(String, String)> {
        let mut steps: Vec<u64> = match self.most {
            0..=LEVELS => (0..=self.most)
                .map(|level| (level * 100 + self.most / 2) / self.most)
                .collect(),
            _ => QUARTERS.to_vec(),
        };
        if !steps.contains(&self.percent()) {
            steps.push(self.percent());
            steps.sort_unstable();
        }
        let label = |step: u64| match step {
            0 => t("Off", &[]),
            100 => t("Full", &[]),
            step => format!("{step}%"),
        };
        let pair = |step: u64| (step.to_string(), label(step));
        steps.into_iter().map(pair).collect()
    }
}

fn set(device: &[&str], percent: &str) -> Vec<String> {
    let value = format!("{percent}%");
    words(&[&["-q"], device, &["set", value.as_str()]].concat())
}

fn night() -> Option<bool> {
    let output = Limit::secs(ASKING)
        .capture(SETTINGS, &["get", NIGHT])
        .ok()?;
    match output.text().trim() {
        "yes" if output.ok() => Some(true),
        "no" if output.ok() => Some(false),
        _ => None,
    }
}

impl Panel {
    fn show_screen(&self, light: Option<Light>) {
        let mut kept = self.screen.borrow_mut();
        if let Some(level) = kept.as_ref() {
            level.row.set_visible(light.is_some());
        }
        let Some(light) = light else {
            return;
        };
        let level = kept.get_or_insert_with(|| {
            let row = Row::slider(&t("Screen", &[]), STEP, 100.0, STEP, 100.0).unit("%");
            let level = Level::new(row, PROGRAM, |value| set(SCREEN, &value.to_string()));
            self.page.insert_before(&level.row, &self.night);
            level
        });
        level.show(i32::try_from(light.percent()).unwrap_or(100));
    }

    fn show_keys(&self, light: Option<Light>) {
        let mut kept = self.keys.borrow_mut();
        if let Some(row) = kept.as_ref() {
            row.set_visible(light.is_some());
        }
        let Some(light) = light else {
            return;
        };
        let now = light.percent().to_string();
        let steps = light.steps();
        let steps: Vec<(&str, &str)> = steps
            .iter()
            .map(|(value, label)| (value.as_str(), label.as_str()))
            .collect();
        let row = kept.get_or_insert_with(|| {
            let row = Row::choice(&t("Keyboard", &[]), &steps, &now);
            let own = row.downgrade();
            let row = row.on_change(move |value| {
                if let Some(row) = own.upgrade() {
                    keep(&row, "", PROGRAM, set(KEYS, value));
                }
            });
            self.page.insert_before(&row, &self.night);
            row
        });
        if row.value() != now {
            row.choices(&steps);
            row.set(&now);
        }
    }

    fn show(&self, news: &News) {
        self.show_screen(news.screen);
        self.show_keys(news.keys);
        let nothing = match (news.screen, news.keys) {
            (None, None) => t("There's no light to change here", &[]),
            _ => String::new(),
        };
        self.title.clone().help(&nothing);
        self.night.set_visible(news.night.is_some());
        if let Some(on) = news.night {
            self.night.set(if on { "yes" } else { "no" });
        }
        let first = self.screen.borrow();
        if let Some(level) = first.as_ref().filter(|_| !self.asked.replace(true)) {
            level.row.grab_focus();
        }
    }
}

pub fn build(shell: &Rc<Shell>) {
    let frame = shell.frame();
    let words_of = t("Brightness", &[]);
    let title = top::title(&frame, &words_of);
    let page = frame.page("light", &words_of, "");
    let help = "Warmer colours on every screen, easier on the eyes at night";
    let night_row = Row::toggle(&t("Night light", &[]), false).help(&t(help, &[]));
    let own = night_row.downgrade();
    let night_row = night_row.on_change(move |value| {
        if let Some(row) = own.upgrade() {
            keep(&row, &t(help, &[]), SETTINGS, words(&["set", NIGHT, value]));
        }
    });
    night_row.set_visible(false);
    page.add(&night_row);
    shell.more(&page, "display", "wdisplays");
    let panel = Panel {
        page,
        title,
        screen: RefCell::default(),
        keys: RefCell::default(),
        night: night_row,
        asked: Cell::new(false),
    };
    feed(
        |teller| {
            let settings = there(SETTINGS);
            loop {
                let news = News {
                    screen: light(SCREEN),
                    keys: light(KEYS),
                    night: settings.then(night).flatten(),
                };
                if !teller.tell(news) {
                    return;
                }
                thread::sleep(EVERY);
            }
        },
        move |news| panel.show(&news),
    );
}
