use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use solanum_common::look::gtk::prelude::*;
use solanum_common::look::gtk::{self, gdk, glib};
use solanum_common::look::{Frame, Page, Row};
use solanum_common::status::Status;
use solanum_common::words::t;

use crate::find::{classed, say};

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
    pub press: String,
    pub more: bool,
}

type Press = Rc<dyn Fn(&str, Act)>;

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
}

pub fn more(frame: &Frame, row: &Row, first: &str, asked: impl Fn() + 'static) {
    let asked = Rc::new(asked);
    let button = gtk::Button::builder()
        .label(t("More", &[]))
        .focusable(false)
        .build();
    let pressed = asked.clone();
    button.connect_clicked(move |_| pressed());
    if let Some(control) = classed::<gtk::Box>(row, "control") {
        control.append(&button);
    }
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(move |_, key, _, _| {
        let more = key == gdk::Key::space;
        if more {
            asked();
        }
        glib::Propagation::from(more)
    });
    row.add_controller(keys);
    let first = first.to_lowercase();
    let words = [t("move", &[]), t("more", &[])];
    let mut pairs = vec![("Up Down", words[0].as_str())];
    if !first.is_empty() {
        pairs.push(("Enter", &first));
    }
    pairs.push(("Space", &words[1]));
    frame.hints(row, &pairs);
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
        })
    }

    fn build(&self, item: &Item) -> Entry {
        let row = match item.press.is_empty() {
            true => Row::note(&item.label, ""),
            false => Row::button(&item.label, &item.press),
        };
        let (press, id) = (self.press.clone(), item.id.clone());
        let row = row.on_change(move |_| press(&id, Act::First));
        if item.more {
            let (press, id) = (self.press.clone(), item.id.clone());
            more(&self.frame, &row, &item.press, move || {
                press(&id, Act::More);
            });
        }
        let item = item.clone();
        self.draw(&item, &row);
        Entry { item, row }
    }

    fn draw(&self, item: &Item, row: &Row) {
        let notes = self.notes.borrow();
        let note = notes.get(&item.id);
        let help = note.map_or(item.help.as_str(), |(_, words)| words.as_str());
        let row = row.clone().whose(&item.word);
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

    pub fn show(&self, items: &[Item]) {
        let stays = |entry: &Entry| items.iter().any(|item| item.id == entry.item.id);
        let all = self.entries.take();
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
            let same = |entry: &Entry| {
                let (old, new) = (&entry.item, item);
                old.id == new.id && old.label == new.label && old.press == new.press
            };
            let kept = before
                .first()
                .filter(|entry| same(entry) && entry.item.more == item.more);
            let entry = match kept.is_some() {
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
