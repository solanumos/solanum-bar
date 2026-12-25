use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bar_forecast::{half, told};
use solanum_common::bus::upower::Sample;
use solanum_common::look::Row;
use solanum_common::look::gtk::prelude::*;
use solanum_common::look::gtk::{self, cairo, glib};
use solanum_common::words::t;

const UNIT: i32 = 4;
const ROWS: i32 = 16;
const COLUMNS: i32 = 102;
const GAP: u64 = 4;
const EVERY: i32 = 6;
const MARKS: usize = 8;
const DOTS: i32 = 2;
const TONES: [(Tone, &str); 3] = [
    (Tone::Ground, "ground"),
    (Tone::Quiet, "quiet"),
    (Tone::Edge, "edge"),
];

pub const DAY: Duration = Duration::from_secs(24 * 60 * 60);
pub const WEEK: Duration = Duration::from_secs(7 * 24 * 60 * 60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tone {
    Ground,
    Quiet,
    Edge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Bar {
    level: u8,
    charging: bool,
}

impl Bar {
    fn high(self) -> i32 {
        ((i32::from(self.level) * ROWS + 50) / 100).max(1)
    }
}

#[derive(Default)]
struct Shown {
    bars: Vec<Option<Bar>>,
    limit: u8,
}

pub struct Graph {
    root: gtk::Box,
    areas: [gtk::DrawingArea; 3],
    times: gtk::Fixed,
    about: gtk::Label,
    shown: Rc<RefCell<Shown>>,
}

fn rising(levels: &[Option<f64>], at: usize) -> bool {
    let now = levels[at];
    let other = |level: &&Option<f64>| **level != now;
    let before = levels[..at].iter().rev().find(other).copied().flatten();
    let after = levels[at + 1..].iter().find(other).copied().flatten();
    let fresh = at > 0 && levels[at - 1] != now;
    match before.is_some() {
        true => before < now && (fresh || after > now),
        false => after > now,
    }
}

fn bars(samples: &[Sample], now: u64, span: u64) -> Vec<Option<Bar>> {
    let columns = COLUMNS as u64;
    let (wide, start) = (span / columns, now.saturating_sub(span));
    let mut before: Option<(u64, f64)> = None;
    let mut levels = Vec::new();
    for column in 0..columns {
        let (from, to) = (start + column * wide, start + (column + 1) * wide);
        let inside = samples.iter().filter(|one| one.at >= from && one.at < to);
        let last = inside.filter(|one| one.value > 0.0).last();
        let seen = match (last, before) {
            (Some(sample), _) => Some((sample.at, sample.value)),
            (None, Some((at, value))) if to.saturating_sub(at) <= GAP * wide => Some((at, value)),
            _ => None,
        };
        levels.push(seen.map(|(_, value)| value));
        before = seen;
    }
    let bar = |(at, level): (usize, &Option<f64>)| {
        level.map(|level| Bar {
            level: level.round().clamp(0.0, 100.0) as u8,
            charging: rising(&levels, at),
        })
    };
    levels.iter().enumerate().map(bar).collect()
}

fn first_mark(from: &glib::DateTime, days: bool) -> Option<glib::DateTime> {
    let (year, month, day) = from.ymd();
    let midnight = glib::DateTime::from_local(year, month, day, 0, 0, 0.0).ok()?;
    match days {
        true => midnight.add_days(1).ok(),
        false => midnight.add_hours((from.hour() / EVERY + 1) * EVERY).ok(),
    }
}

fn hour(time: &glib::DateTime, half: bool) -> String {
    let shown = told(time.hour(), time.minute(), half);
    shown.replace(":00 ", " ")
}

fn marks(now: u64, span: u64) -> Vec<(f64, String)> {
    let days = span > DAY.as_secs();
    let half = half();
    let start = now.saturating_sub(span);
    let from = i64::try_from(start).ok();
    let from = from.and_then(|from| glib::DateTime::from_unix_local(from).ok());
    let mut at = from.and_then(|from| first_mark(&from, days));
    let mut found = Vec::new();
    while let Some(time) = at.filter(|_| found.len() < MARKS) {
        let seconds = u64::try_from(time.to_unix()).unwrap_or(0);
        if seconds >= now {
            break;
        }
        let part = seconds.saturating_sub(start) as f64 / span as f64;
        let label = match days {
            true => time.format("%a").unwrap_or_default().to_string(),
            false => hour(&time, half),
        };
        found.push((part, label));
        at = match days {
            true => time.add_days(1).ok(),
            false => time.add_hours(EVERY).ok(),
        };
    }
    found
}

impl Shown {
    fn lit(&self, tone: Tone, x: i32, up: i32) -> bool {
        let bar = usize::try_from(x).ok().and_then(|x| self.bars.get(x));
        let bar = bar.copied().flatten();
        let (high, charging) = bar.map_or((0, false), |bar| (bar.high(), bar.charging));
        let filled = up + 1 < high;
        let limit = i32::from(self.limit) * ROWS / 100;
        let dotted = (1..ROWS).contains(&limit) && up + 1 == limit && x % DOTS == 0;
        match tone {
            Tone::Ground => filled && !charging,
            Tone::Quiet => (filled && charging) != dotted,
            Tone::Edge => up + 1 == high,
        }
    }

    fn paint(&self, tone: Tone, area: &gtk::DrawingArea, cr: &cairo::Context) {
        let colour = area.color();
        let parts = [colour.red(), colour.green(), colour.blue()].map(f64::from);
        cr.set_source_rgb(parts[0], parts[1], parts[2]);
        for (x, up) in (0..COLUMNS).flat_map(|x| (0..ROWS).map(move |up| (x, up))) {
            if self.lit(tone, x, up) {
                let (left, top) = (x * UNIT, (ROWS - 1 - up) * UNIT);
                cr.rectangle(left.into(), top.into(), UNIT.into(), UNIT.into());
            }
        }
        if tone == Tone::Quiet {
            let (wide, high) = (COLUMNS * UNIT, ROWS * UNIT);
            cr.rectangle(0.0, f64::from(high - 1), wide.into(), 1.0);
        }
        let _ = cr.fill();
    }
}

impl Graph {
    pub fn below(row: &Row) -> Graph {
        let shown: Rc<RefCell<Shown>> = Rc::default();
        let areas = TONES.map(|(tone, class)| {
            let area = gtk::DrawingArea::builder()
                .content_width(COLUMNS * UNIT)
                .content_height(ROWS * UNIT)
                .build();
            area.add_css_class(class);
            let drawn = shown.clone();
            area.set_draw_func(move |area, cr, _, _| drawn.borrow().paint(tone, area, cr));
            area
        });
        let layers = gtk::Overlay::new();
        layers.add_css_class("graph");
        layers.set_halign(gtk::Align::Start);
        layers.set_child(Some(&areas[0]));
        for area in &areas[1..] {
            layers.add_overlay(area);
        }
        let times = gtk::Fixed::new();
        let root = gtk::Box::new(gtk::Orientation::Vertical, 4);
        root.append(&layers);
        root.append(&times);
        let about = gtk::Label::builder().xalign(0.0).build();
        about.add_css_class("time");
        root.append(&about);
        root.set_visible(false);
        if let Some(column) = row.child().and_downcast::<gtk::Box>() {
            column.append(&root);
        }
        Graph {
            root,
            areas,
            times,
            about,
            shown,
        }
    }

    pub fn limit(&self, limit: u8) {
        if std::mem::replace(&mut self.shown.borrow_mut().limit, limit) != limit {
            self.redraw();
        }
    }

    fn redraw(&self) {
        for area in &self.areas {
            area.queue_draw();
        }
    }

    pub fn draw(&self, samples: &[Sample], span: Duration) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let (now, span) = (now.unwrap_or_default().as_secs(), span.as_secs());
        let bars = bars(samples, now, span);
        self.root.set_visible(bars.iter().any(Option::is_some));
        while let Some(old) = self.times.first_child() {
            self.times.remove(&old);
        }
        self.about.set_label(&match span > DAY.as_secs() {
            true => t("Charge in the last 7 days", &[]),
            false => t("Charge in the last 24 hours", &[]),
        });
        let wide = f64::from(COLUMNS * UNIT);
        for (at, words) in marks(now, span) {
            let label = gtk::Label::new(Some(&words));
            label.add_css_class("time");
            self.times.put(&label, 0.0, 0.0);
            let room = f64::from(label.measure(gtk::Orientation::Horizontal, -1).1);
            let left = (at * wide - room / 2.0).clamp(0.0, (wide - room).max(0.0));
            self.times.move_(&label, left.round(), 0.0);
        }
        self.shown.borrow_mut().bars = bars;
        self.redraw();
    }
}
