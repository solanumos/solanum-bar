use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use solanum_common::bus::upower::Sample;
use solanum_common::look::Row;
use solanum_common::look::gtk::prelude::*;
use solanum_common::look::gtk::{self, cairo, glib};

const UNIT: i32 = 4;
const ROWS: i32 = 16;
const COLUMNS: i32 = 104;
const GAP: u64 = 4;
const EVERY: i32 = 6;
const MARKS: usize = 8;
const LABEL: f64 = 34.0;

pub const DAY: Duration = Duration::from_secs(24 * 60 * 60);
pub const WEEK: Duration = Duration::from_secs(7 * 24 * 60 * 60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Bar {
    level: u8,
    charging: bool,
}

#[derive(Default)]
struct Shown {
    bars: Vec<Option<Bar>>,
    marks: Vec<f64>,
    limit: u8,
}

pub struct Graph {
    root: gtk::Box,
    area: gtk::DrawingArea,
    times: gtk::Fixed,
    shown: Rc<RefCell<Shown>>,
}

fn bars(samples: &[Sample], now: u64, span: u64) -> Vec<Option<Bar>> {
    let columns = COLUMNS as u64;
    let (wide, start) = (span / columns, now.saturating_sub(span));
    let mut before: Option<(u64, f64)> = None;
    let mut bars = Vec::new();
    for column in 0..columns {
        let (from, to) = (start + column * wide, start + (column + 1) * wide);
        let inside = samples.iter().filter(|one| one.at >= from && one.at < to);
        let last = inside.filter(|one| one.value > 0.0).last();
        let seen = match (last, before) {
            (Some(sample), _) => Some((sample.at, sample.value)),
            (None, Some((at, value))) if to.saturating_sub(at) <= GAP * wide => Some((at, value)),
            _ => None,
        };
        bars.push(seen.map(|(_, value)| Bar {
            level: value.round().clamp(0.0, 100.0) as u8,
            charging: before.is_some_and(|(_, last)| value > last),
        }));
        before = seen;
    }
    bars
}

fn first_mark(from: &glib::DateTime, days: bool) -> Option<glib::DateTime> {
    let (year, month, day) = from.ymd();
    let midnight = glib::DateTime::from_local(year, month, day, 0, 0, 0.0).ok()?;
    match days {
        true => midnight.add_days(1).ok(),
        false => midnight.add_hours((from.hour() / EVERY + 1) * EVERY).ok(),
    }
}

fn marks(now: u64, span: u64) -> Vec<(f64, String)> {
    let days = span > DAY.as_secs();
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
        let label = time.format(if days { "%a" } else { "%H:%M" });
        found.push((part, label.unwrap_or_default().to_string()));
        at = match days {
            true => time.add_days(1).ok(),
            false => time.add_hours(EVERY).ok(),
        };
    }
    found
}

fn dots(cr: &cairo::Context, row: i32, every: usize) {
    for x in (0..COLUMNS).step_by(every) {
        square(cr, x, row);
    }
}

fn square(cr: &cairo::Context, x: i32, up: i32) {
    let (left, top) = (x * UNIT, (ROWS - 1 - up) * UNIT);
    cr.rectangle(left.into(), top.into(), UNIT.into(), UNIT.into());
}

fn paint(area: &gtk::DrawingArea, cr: &cairo::Context, shown: &Shown) {
    let colour = area.color();
    let parts = [colour.red(), colour.green(), colour.blue()].map(f64::from);
    cr.set_source_rgba(parts[0], parts[1], parts[2], 0.35);
    dots(cr, ROWS - 1, 4);
    dots(cr, ROWS / 2, 4);
    if (1..100).contains(&shown.limit) {
        dots(cr, i32::from(shown.limit) * ROWS / 100 - 1, 2);
    }
    for mark in &shown.marks {
        let x = (mark * f64::from(COLUMNS)) as i32;
        (0..ROWS).step_by(4).for_each(|up| square(cr, x, up));
    }
    let _ = cr.fill();
    cr.set_source_rgb(parts[0], parts[1], parts[2]);
    for (x, bar) in (0..).zip(&shown.bars) {
        let Some(bar) = bar else {
            continue;
        };
        let high = ((i32::from(bar.level) * ROWS + 50) / 100).max(1);
        let lit = |up: &i32| !bar.charging || *up == high - 1 || (x + up) % 2 == 0;
        (0..high).filter(lit).for_each(|up| square(cr, x, up));
    }
    let _ = cr.fill();
}

impl Graph {
    pub fn below(row: &Row) -> Graph {
        let area = gtk::DrawingArea::builder()
            .content_width(COLUMNS * UNIT)
            .content_height(ROWS * UNIT)
            .halign(gtk::Align::Start)
            .build();
        area.add_css_class("graph");
        let shown: Rc<RefCell<Shown>> = Rc::default();
        let drawn = shown.clone();
        area.set_draw_func(move |area, cr, _, _| paint(area, cr, &drawn.borrow()));
        let times = gtk::Fixed::new();
        let root = gtk::Box::new(gtk::Orientation::Vertical, 4);
        root.append(&area);
        root.append(&times);
        root.set_visible(false);
        if let Some(column) = row.child().and_downcast::<gtk::Box>() {
            column.append(&root);
        }
        Graph {
            root,
            area,
            times,
            shown,
        }
    }

    pub fn draw(&self, samples: &[Sample], span: Duration, limit: u8) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let (now, span) = (now.unwrap_or_default().as_secs(), span.as_secs());
        let bars = bars(samples, now, span);
        self.root.set_visible(bars.iter().any(Option::is_some));
        while let Some(old) = self.times.first_child() {
            self.times.remove(&old);
        }
        let marks = marks(now, span);
        let wide = f64::from(COLUMNS * UNIT);
        for (at, words) in &marks {
            let label = gtk::Label::new(Some(words));
            label.add_css_class("time");
            let left = (at * wide - LABEL / 2.0).clamp(0.0, wide - LABEL);
            self.times.put(&label, left, 0.0);
        }
        self.shown.replace(Shown {
            bars,
            marks: marks.into_iter().map(|(at, _)| at).collect(),
            limit,
        });
        self.area.queue_draw();
    }
}
