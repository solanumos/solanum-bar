use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use bar_forecast::{half, told};
use solanum_common::config::Conf;
use solanum_common::look::gtk::prelude::*;
use solanum_common::look::gtk::{self, gdk, glib};
use solanum_common::look::{Frame, Row};
use solanum_common::run::Limit;
use solanum_common::words::t;

use crate::calendars::{Date, Other};
use crate::shell::Shell;

const ROWS: i32 = 6;
const WEEK: i32 = 7;
const THURSDAY: i32 = 4;
const TICK: Duration = Duration::from_secs(20);

struct Look {
    first: i32,
    weeks: bool,
    other: Option<Other>,
    zones: Vec<(String, Option<glib::TimeZone>)>,
}

struct Calendar {
    look: Look,
    month: gtk::Label,
    second: gtk::Label,
    grid: gtk::Grid,
    places: Vec<Row>,
    today: RefCell<glib::DateTime>,
    chosen: RefCell<glib::DateTime>,
    moved: Cell<bool>,
    week: Cell<(i32, i32)>,
}

fn locale_first() -> i32 {
    let asked = Limit::secs(2).capture("locale", &["week-1stday", "first_weekday"]);
    let text = asked.map(|output| output.text()).unwrap_or_default();
    let mut lines = text.lines().map(str::trim);
    let monday = lines.next() == Some("19971201");
    let first: i32 = lines.next().and_then(|line| line.parse().ok()).unwrap_or(1);
    let day = first + i32::from(monday) - 1;
    if day.rem_euclid(WEEK) == 0 {
        WEEK
    } else {
        day.rem_euclid(WEEK)
    }
}

impl Look {
    fn read() -> Look {
        let conf = Conf::load("bar", "calendar.conf");
        let word = |key, words: &[&str]| conf.word(key, words).unwrap_or_default();
        let first = match word("first", &["locale", "monday", "saturday", "sunday"]).as_str() {
            "monday" => 1,
            "saturday" => 6,
            "sunday" => WEEK,
            _ => locale_first(),
        };
        let zones = conf.text("zones").unwrap_or_default().split_whitespace();
        let zone = |id: &str| {
            let zone = glib::TimeZone::new(Some(id));
            let known = zone.identifier() == id;
            (id.to_string(), known.then_some(zone))
        };
        Look {
            first,
            weeks: conf.yes("weeks") == Some(true),
            other: Other::named(&word("second", &["none", "islamic", "persian", "hebrew"])),
            zones: zones.map(zone).collect(),
        }
    }
}

fn now() -> glib::DateTime {
    glib::DateTime::now_local().unwrap_or_else(|_| {
        glib::DateTime::from_unix_utc(0).expect("the first second of 1970 is a date")
    })
}

fn plain(date: &glib::DateTime) -> Date {
    Date {
        year: date.year().into(),
        month: date.month().into(),
        day: date.day_of_month().into(),
    }
}

fn same(one: &glib::DateTime, other: &glib::DateTime) -> bool {
    one.ymd() == other.ymd()
}

fn days(date: &glib::DateTime, by: i32) -> glib::DateTime {
    date.add_days(by).unwrap_or_else(|_| date.clone())
}

fn cell(text: &str, class: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.add_css_class(class);
    label
}

fn small(text: &str, class: &str) -> gtk::Label {
    let label = cell(text, class);
    label.add_css_class("heading");
    label
}

fn city(zone: &str) -> String {
    let name = zone.rsplit('/').next().unwrap_or(zone);
    name.replace('_', " ")
}

fn see(grid: &gtk::Grid, (row, last): (i32, i32)) -> Option<()> {
    let view = grid.ancestor(gtk::ScrolledWindow::static_type())?;
    let view = view.downcast::<gtk::ScrolledWindow>().ok()?;
    let whole = view.child().and_downcast::<gtk::Viewport>()?.child()?;
    let week = grid.child_at(0, row + 1)?.compute_bounds(&whole)?;
    let along = view.vadjustment();
    let top = f64::from(week.y());
    let from = if row == 0 { 0.0 } else { top };
    let to = match row == last {
        true => along.upper(),
        false => top + f64::from(week.height()),
    };
    if from < along.value() {
        along.set_value(from);
    } else if to > along.value() + along.page_size() {
        along.set_value(from.min(to - along.page_size()));
    }
    Some(())
}

impl Calendar {
    fn see(&self) {
        let (week, drawn) = (self.week.get(), Cell::new(false));
        self.grid.add_tick_callback(move |grid, _| {
            if !drawn.replace(true) {
                return glib::ControlFlow::Continue;
            }
            see(grid, week);
            glib::ControlFlow::Break
        });
    }

    fn heads(&self) {
        let lead = i32::from(self.look.weeks);
        let chosen = self.chosen.borrow();
        let back = chosen.day_of_week() - self.look.first;
        for at in 0..WEEK {
            let date = days(&chosen, at - back.rem_euclid(WEEK));
            let name = date.format("%a").unwrap_or_default();
            self.grid
                .attach(&small(&name, "weekday"), at + lead, 0, 1, 1);
        }
    }

    fn day(&self, date: &glib::DateTime, month: i32) -> gtk::Box {
        let day = gtk::Box::new(gtk::Orientation::Vertical, 0);
        day.add_css_class("day");
        day.append(&cell(&date.day_of_month().to_string(), "figures"));
        if let Some(other) = self.look.other {
            let second = other.date(plain(date)).day.to_string();
            day.append(&small(&second, "second"));
        }
        if date.month() != month {
            day.add_css_class("other");
        }
        if same(date, &self.today.borrow()) {
            day.add_css_class("today");
        }
        if self.moved.get() && same(date, &self.chosen.borrow()) {
            day.add_css_class("chosen");
        }
        day
    }

    fn draw(&self) {
        while let Some(child) = self.grid.first_child() {
            self.grid.remove(&child);
        }
        self.heads();
        let chosen = self.chosen.borrow().clone();
        let month = chosen.month();
        let first = days(&chosen, 1 - chosen.day_of_month());
        let last = days(&first.add_months(1).unwrap_or_else(|_| first.clone()), -1);
        let name = chosen.format("%B %Y").unwrap_or_default();
        self.month.set_text(&name);
        let second = self.look.other;
        let second = second.map(|other| other.months(plain(&first), plain(&last)));
        self.second.set_visible(second.is_some());
        self.second.set_text(&second.unwrap_or_default());
        let lead = i32::from(self.look.weeks);
        let before = (first.day_of_week() - self.look.first).rem_euclid(WEEK);
        let start = days(&first, -before);
        let week = |date: &glib::DateTime| (date.day_of_month() - 1 + before) / WEEK;
        self.week.set((week(&chosen), week(&last)));
        for row in 0..ROWS {
            let begin = days(&start, row * WEEK);
            if self.look.weeks {
                let ahead = (THURSDAY - begin.day_of_week()).rem_euclid(WEEK);
                let number = days(&begin, ahead).week_of_year().to_string();
                self.grid.attach(&small(&number, "week"), 0, row + 1, 1, 1);
            }
            for column in 0..WEEK {
                let date = days(&begin, column);
                let day = self.day(&date, month);
                self.grid.attach(&day, column + lead, row + 1, 1, 1);
            }
        }
        let told = chosen.format("%A %-d %B %Y").unwrap_or_default();
        self.grid
            .update_property(&[gtk::accessible::Property::Label(&told)]);
    }

    fn go(&self, date: glib::DateTime) {
        self.moved.set(!same(&date, &self.today.borrow()));
        self.chosen.replace(date);
        self.draw();
        self.see();
    }

    fn shift(&self, months: i32) {
        let date = self.chosen.borrow().add_months(months);
        if let Ok(date) = date {
            self.go(date);
        }
    }

    fn key(&self, key: gdk::Key) -> bool {
        let next = match self.grid.direction() {
            gtk::TextDirection::Rtl => -1,
            _ => 1,
        };
        let by = match key {
            gdk::Key::Left | gdk::Key::KP_Left => -next,
            gdk::Key::Right | gdk::Key::KP_Right => next,
            gdk::Key::Up | gdk::Key::KP_Up => -WEEK,
            gdk::Key::Down | gdk::Key::KP_Down => WEEK,
            gdk::Key::Page_Up | gdk::Key::KP_Page_Up => {
                self.shift(-1);
                return true;
            }
            gdk::Key::Page_Down | gdk::Key::KP_Page_Down => {
                self.shift(1);
                return true;
            }
            gdk::Key::Home | gdk::Key::KP_Home => {
                self.go(now());
                return true;
            }
            _ => return false,
        };
        let date = days(&self.chosen.borrow(), by);
        self.go(date);
        true
    }

    fn tick(&self) {
        let fresh = now();
        let before = self.today.replace(fresh.clone());
        if !same(&before, &fresh) {
            match self.moved.get() {
                true => self.draw(),
                false => self.go(fresh),
            }
        }
        let half = half();
        for (row, (_, zone)) in self.places.iter().zip(&self.look.zones) {
            let there = zone
                .as_ref()
                .and_then(|zone| glib::DateTime::now(zone).ok());
            let there = there.and_then(|there| {
                let day = there.format("%a").ok()?;
                let time = told(there.hour(), there.minute(), half);
                Some(format!("{day} {time}"))
            });
            let unknown = t("isn't a time zone", &[]);
            row.set(there.as_ref().unwrap_or(&unknown));
        }
    }
}

fn head(calendar: &Rc<Calendar>) -> gtk::Box {
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    calendar.month.set_hexpand(true);
    calendar.month.set_xalign(0.0);
    let sides = [
        (-1, "pan-start-symbolic", "The month before"),
        (1, "pan-end-symbolic", "The month after"),
    ];
    let [before, after] = sides.map(|(by, sign, words)| {
        let button = gtk::Button::from_icon_name(sign);
        button.add_css_class("name");
        button.set_valign(gtk::Align::Center);
        button.set_focusable(false);
        button.update_property(&[gtk::accessible::Property::Label(&t(words, &[]))]);
        let weak = Rc::downgrade(calendar);
        button.connect_clicked(move |_| {
            if let Some(calendar) = weak.upgrade() {
                calendar.shift(by);
            }
        });
        button
    });
    line.append(&calendar.month);
    line.append(&before);
    line.append(&after);
    calendar.second.set_xalign(0.0);
    let head = gtk::Box::new(gtk::Orientation::Vertical, 4);
    head.add_css_class("month");
    head.append(&line);
    head.append(&calendar.second);
    head
}

fn letter(key: gdk::Key, held: gdk::ModifierType) -> bool {
    let command = gdk::ModifierType::CONTROL_MASK
        | gdk::ModifierType::ALT_MASK
        | gdk::ModifierType::SUPER_MASK;
    let sign = key.to_unicode().is_some_and(|sign| !sign.is_control());
    sign && !held.intersects(command)
}

fn keys(frame: &Frame, calendar: &Rc<Calendar>) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = Rc::downgrade(calendar);
    keys.connect_key_pressed(move |_, key, _, held| {
        let calendar = weak.upgrade();
        let done = calendar.is_some_and(|calendar| calendar.key(key));
        glib::Propagation::from(done || letter(key, held))
    });
    calendar.grid.add_controller(keys);
    let words = [t("days", &[]), t("months", &[]), t("today", &[])];
    frame.hints(
        &calendar.grid,
        &[
            ("Arrows", &words[0]),
            ("PgUp PgDn", &words[1]),
            ("Home", &words[2]),
        ],
    );
}

pub fn build(shell: &Rc<Shell>) {
    let frame = shell.frame();
    shell.window.set_title(Some(&t("Calendar", &[])));
    let look = Look::read();
    let places: Vec<Row> = look
        .zones
        .iter()
        .map(|(id, zone)| match zone {
            Some(_) => Row::note(&city(id), ""),
            None => Row::note(id, ""),
        })
        .collect();
    let grid = gtk::Grid::builder()
        .accessible_role(gtk::AccessibleRole::Group)
        .column_homogeneous(true)
        .focusable(true)
        .build();
    grid.add_css_class("days");
    let calendar = Rc::new(Calendar {
        look,
        month: cell("", "title"),
        second: cell("", "help"),
        grid,
        places,
        today: RefCell::new(now()),
        chosen: RefCell::new(now()),
        moved: Cell::new(false),
        week: Cell::default(),
    });
    frame.top().append(&head(&calendar));
    frame.page("month", "", "").append(&calendar.grid);
    let words = t("Elsewhere", &[]);
    let elsewhere = frame.page("elsewhere", &words, "");
    elsewhere.heading(&words);
    for row in &calendar.places {
        elsewhere.add(row);
    }
    keys(&frame, &calendar);
    calendar.draw();
    calendar.tick();
    let view = calendar.grid.ancestor(gtk::ScrolledWindow::static_type());
    if let Some(view) = view.and_downcast::<gtk::ScrolledWindow>() {
        let weak = Rc::downgrade(&calendar);
        view.vadjustment().connect_page_size_notify(move |_| {
            if let Some(calendar) = weak.upgrade() {
                calendar.see();
            }
        });
    }
    let grid = calendar.grid.clone();
    shell.window.connect_map(move |_| {
        let grid = grid.clone();
        glib::idle_add_local_once(move || {
            grid.grab_focus();
        });
    });
    let ticks = glib::timeout_add_local(TICK, move || {
        calendar.tick();
        glib::ControlFlow::Continue
    });
    shell.at_the_end(move || ticks.remove());
}
