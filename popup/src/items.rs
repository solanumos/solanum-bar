use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use solanum_common::look::gtk::prelude::*;
use solanum_common::look::gtk::{self, gdk, glib};
use solanum_common::look::{Frame, Page, Row};
use solanum_common::status::Status;
use solanum_common::words::t;

use crate::find::{classed, say, typed};
use crate::top;

const LETTER: i32 = 4;
const SOONER: f64 = 0.75;
const AIMING: Duration = Duration::from_millis(600);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    First,
    More,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Item {
    pub id: String,
    pub label: String,
    pub word: String,
    pub help: String,
    pub figure: String,
    pub press: String,
    pub more: bool,
    pub on: bool,
}

type Press = Rc<dyn Fn(&str, Act)>;
type Moved = Rc<Cell<Option<(Instant, i32)>>>;

struct Entry {
    item: Item,
    row: Row,
}

pub struct Items {
    frame: Frame,
    page: Page,
    above: Row,
    entries: RefCell<Vec<Entry>>,
    notes: RefCell<HashMap<String, (Status, String)>>,
    press: Press,
    moved: Moved,
    shown: Cell<bool>,
    wide: Cell<bool>,
}

fn just_marked(row: &Row) -> Rc<Cell<bool>> {
    let near = gtk::StateFlags::PRELIGHT | gtk::StateFlags::FOCUS_WITHIN;
    let fresh = Rc::new(Cell::new(false));
    let marked = fresh.clone();
    row.connect_state_flags_changed(move |row, before| {
        if !before.intersects(near) && row.state_flags().intersects(near) {
            marked.set(true);
            let marked = marked.clone();
            glib::idle_add_local_once(move || marked.set(false));
        }
    });
    fresh
}

pub fn press(row: &Row, button: &gtk::Button, act: impl Fn() + 'static) {
    let (fresh, unseen) = (just_marked(row), Rc::new(Cell::new(false)));
    let tap = gtk::GestureClick::builder()
        .touch_only(true)
        .propagation_phase(gtk::PropagationPhase::Capture)
        .build();
    let landed = unseen.clone();
    tap.connect_pressed(move |_, _, _, _| landed.set(fresh.get()));
    let forget = unseen.clone();
    tap.connect_cancel(move |_, _| forget.set(false));
    button.add_controller(tap);
    let on = row.downgrade();
    button.connect_clicked(move |_| match on.upgrade().filter(|_| unseen.take()) {
        Some(row) => {
            row.activate();
        }
        None => act(),
    });
}

pub fn more(frame: &Frame, row: &Row, own: &[(&str, &str)], asked: impl Fn() + 'static) {
    let asked = Rc::new(asked);
    let button = gtk::Button::builder()
        .label(t("More", &[]))
        .focusable(false)
        .build();
    let pressed = asked.clone();
    press(row, &button, move || pressed());
    if let Some(control) = classed::<gtk::Box>(row, "control") {
        match typed::<gtk::DropDown>(&control) {
            Some(_) => control.prepend(&button),
            None => control.append(&button),
        }
    }
    let touch = gtk::GestureLongPress::builder()
        .touch_only(true)
        .delay_factor(SOONER)
        .propagation_phase(gtk::PropagationPhase::Capture)
        .build();
    let held = asked.clone();
    touch.connect_pressed(move |touch, _, _| {
        touch.set_state(gtk::EventSequenceState::Claimed);
        held();
    });
    row.add_controller(touch);
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(move |_, key, _, _| {
        let more = key == gdk::Key::space;
        if more {
            asked();
        }
        glib::Propagation::from(more)
    });
    row.add_controller(keys);
    let more = t("more", &[]);
    let key = if own.is_empty() { "Enter" } else { "Space" };
    frame.hints(row, &[own, &[(key, more.as_str())]].concat());
}

fn over(row: &Row) {
    let control = classed::<gtk::Box>(row, "control");
    let figure = classed::<gtk::Label>(row, "detail");
    let line = control.as_ref().and_then(|control| control.parent());
    let line = line.and_downcast::<gtk::Box>();
    let Some(((control, figure), line)) = control.zip(figure).zip(line) else {
        return;
    };
    control.remove(&figure);
    line.remove(&control);
    figure.add_css_class("figure");
    figure.set_halign(gtk::Align::End);
    figure.set_can_target(false);
    let layers = gtk::Overlay::new();
    layers.set_child(Some(&control));
    layers.add_overlay(&figure);
    line.append(&layers);
}

fn hold(above: &Row, moved: &Moved) {
    let Some(list) = above.parent().and_downcast::<gtk::ListBox>() else {
        return;
    };
    let press = gtk::GestureClick::builder()
        .propagation_phase(gtk::PropagationPhase::Capture)
        .build();
    let (rows, moved) = (list.downgrade(), moved.clone());
    press.connect_pressed(move |press, _, _, y| {
        let row = rows.upgrade().and_then(|rows| rows.row_at_y(y as i32));
        let at = row.map_or(-1, |row| row.index());
        let late = |(when, from): (Instant, i32)| at >= from && when.elapsed() < AIMING;
        if moved.get().is_some_and(late) {
            press.set_state(gtk::EventSequenceState::Claimed);
        }
    });
    list.add_controller(press);
}

impl Items {
    pub fn new(
        frame: &Frame,
        page: &Page,
        above: &Row,
        press: impl Fn(&str, Act) + 'static,
    ) -> Rc<Items> {
        Rc::new(Items {
            frame: frame.clone(),
            page: page.clone(),
            above: above.clone(),
            entries: RefCell::default(),
            notes: RefCell::default(),
            press: Rc::new(press),
            moved: Moved::default(),
            shown: Cell::new(false),
            wide: Cell::new(false),
        })
    }

    pub fn steady(self: Rc<Self>) -> Rc<Items> {
        hold(&self.above, &self.moved);
        self
    }

    pub fn wide(self: Rc<Self>) -> Rc<Items> {
        self.wide.set(true);
        self
    }

    fn build(&self, item: &Item) -> Entry {
        let (row, first) = match (item.press.is_empty(), item.more) {
            (true, false) => (Row::note(&item.label, ""), Act::First),
            (true, true) => (Row::button(&item.label, ""), Act::More),
            (false, _) => (Row::button(&item.label, &item.press), Act::First),
        };
        let (press, id) = (self.press.clone(), item.id.clone());
        let row = row.on_change(move |_| press(&id, first));
        if item.more {
            let word = item.press.to_lowercase();
            let own = &[("Enter", word.as_str())][usize::from(word.is_empty())..];
            let (press, id) = (self.press.clone(), item.id.clone());
            more(&self.frame, &row, own, move || press(&id, Act::More));
        }
        if !item.figure.is_empty() {
            over(&row);
        }
        if self.wide.get() {
            row.add_css_class("letter");
            top::below(&row, LETTER);
        }
        let item = item.clone();
        self.draw(&item, &row);
        Entry { item, row }
    }

    fn draw(&self, item: &Item, row: &Row) {
        let notes = self.notes.borrow();
        let note = notes.get(&item.id);
        let help = note.map_or(item.help.as_str(), |(_, words)| words.as_str());
        let busy = note.is_some_and(|(status, _)| *status == Status::Running);
        let row = row.clone().tag(if busy { "" } else { &item.word });
        row.beside(&item.figure);
        say(&row, note.map(|(status, _)| *status), help);
    }

    pub fn say(&self, id: &str, status: Status, words: &str) {
        let note = (status, words.to_string());
        self.notes.borrow_mut().insert(id.to_string(), note);
        self.again(id);
    }

    pub fn hush(&self, id: &str) {
        self.notes.borrow_mut().remove(id);
        self.again(id);
    }

    pub fn busy(&self, id: &str) -> bool {
        let notes = self.notes.borrow();
        notes
            .get(id)
            .is_some_and(|(status, _)| *status == Status::Running)
    }

    fn again(&self, id: &str) {
        let entries = self.entries.borrow();
        if let Some(entry) = entries.iter().find(|entry| entry.item.id == id) {
            self.draw(&entry.item, &entry.row);
        }
    }

    pub fn first(&self) -> Option<Row> {
        let entries = self.entries.borrow();
        entries.first().map(|entry| entry.row.clone())
    }

    pub fn row(&self, id: &str) -> Option<Row> {
        let entries = self.entries.borrow();
        let entry = entries.iter().find(|entry| entry.item.id == id);
        entry.map(|entry| entry.row.clone())
    }

    pub fn chosen(&self) -> Option<String> {
        let entries = self.entries.borrow();
        let entry = entries.iter().find(|entry| entry.row.is_focus());
        entry.map(|entry| entry.item.id.clone())
    }

    fn forgive(&self, all: &[Entry], items: &[Item]) {
        let mut notes = self.notes.borrow_mut();
        for Entry { item: old, .. } in all.iter().filter(|entry| !entry.item.on) {
            let works = items.iter().any(|item| item.id == old.id && item.on);
            let failed = |(status, _): &(Status, String)| *status == Status::Fail;
            if works && notes.get(&old.id).is_some_and(failed) {
                notes.remove(&old.id);
            }
        }
    }

    pub fn show(&self, items: &[Item]) {
        let stays = |entry: &Entry| items.iter().any(|item| item.id == entry.item.id);
        let all = self.entries.take();
        let there = |(entry, item): &(&Entry, &Item)| {
            entry.item.id == item.id && entry.item.press == item.press
        };
        let still = all.iter().zip(items).take_while(there).count();
        if self.shown.replace(true) && still < all.len().max(items.len()) {
            let from = self.above.index() + 1 + i32::try_from(still).unwrap_or(0);
            self.moved.set(Some((Instant::now(), from)));
        }
        self.forgive(&all, items);
        if let Some(at) = all.iter().position(|entry| entry.row.has_focus()) {
            let (before, after) = (&all[..at], &all[at..]);
            let next = after
                .iter()
                .chain(before.iter().rev())
                .find(|one| stays(one));
            next.map_or(&self.above, |entry| &entry.row).grab_focus();
        }
        let (mut before, gone): (Vec<Entry>, Vec<Entry>) = all.into_iter().partition(stays);
        for entry in gone {
            self.page.remove(&entry.row);
        }
        let mut after: Vec<Entry> = Vec::new();
        let mut above = self.above.clone();
        for item in items {
            let same = |entry: &&Entry| {
                let (old, new) = (&entry.item, item);
                let shape = |item: &Item| (item.more, item.figure.is_empty());
                let words = old.id == new.id && old.label == new.label && old.press == new.press;
                words && shape(old) == shape(new)
            };
            let entry = match before.first().filter(same).is_some() {
                true => {
                    let mut entry = before.remove(0);
                    entry.item = item.clone();
                    self.draw(&entry.item, &entry.row);
                    entry
                }
                false => {
                    let entry = self.build(item);
                    self.page.insert_after(&entry.row, &above);
                    if let Some(at) = before.iter().position(|old| old.item.id == item.id) {
                        let old = before.remove(at);
                        if old.row.has_focus() {
                            entry.row.grab_focus();
                        }
                        self.page.remove(&old.row);
                    }
                    entry
                }
            };
            above = entry.row.clone();
            after.push(entry);
        }
        for entry in before {
            self.page.remove(&entry.row);
        }
        self.entries.replace(after);
    }
}
