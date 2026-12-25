use std::cell::RefCell;

use solanum_common::look::gtk::prelude::*;
use solanum_common::look::gtk::{self, pango};
use solanum_common::look::{Frame, Row};

use crate::find::{classed, labels, typed, usual};

const LINES: i32 = 2;

pub fn below(row: &Row, gap: i32) {
    let column = row.child().and_downcast::<gtk::Box>();
    let Some((column, help)) = column.zip(classed::<gtk::Label>(row, "help")) else {
        return;
    };
    if let Some(text) = help.parent().and_downcast::<gtk::Box>() {
        text.remove(&help);
    }
    column.set_spacing(gap);
    column.append(&help);
}

pub fn dress(row: &Row) {
    row.add_css_class("head");
    labels(row, &|label| {
        if label.has_css_class("label") {
            label.set_lines(LINES);
            label.set_ellipsize(pango::EllipsizeMode::End);
        }
        if label.has_css_class("label") || label.has_css_class("detail") {
            label.add_css_class("title");
        }
    });
    below(row, 0);
}

pub fn put(frame: &Frame, row: &Row) {
    dress(row);
    frame.top().add(row);
}

pub fn name(row: &Row) {
    let said = RefCell::new(Vec::new());
    labels(row, &|label| {
        let part = label.has_css_class("title") || label.has_css_class("help");
        if part && !label.text().is_empty() {
            said.borrow_mut().push(label.text().to_string());
        }
    });
    if let Some(window) = row.root().and_downcast::<gtk::Window>() {
        window.set_title(Some(&said.take().join(". ")));
    }
}

pub fn title(frame: &Frame, words: &str) -> Row {
    let row = Row::note(words, "");
    put(frame, &row);
    name(&row);
    row
}

pub fn switch(frame: &Frame, words: &str, what: &str) -> Row {
    let row = Row::toggle(words, false);
    if let Some(said) = classed::<gtk::Label>(&row, "detail") {
        said.set_css_classes(&["word", "whose"]);
        said.set_wrap(false);
    }
    if let Some(switch) = typed::<gtk::Switch>(&row) {
        switch.set_valign(gtk::Align::Center);
    }
    row.beside(what);
    put(frame, &row);
    works(&row, false);
    name(&row);
    row
}

pub fn tell(row: &Row, words: &str) {
    usual(row, words);
    name(row);
}

pub fn works(row: &Row, works: bool) {
    if let Some(control) = classed::<gtk::Box>(row, "control") {
        control.set_visible(works);
    }
    row.set_activatable(works);
    row.set_focusable(works);
    let window = row.root().and_downcast::<gtk::Window>();
    if let Some(window) = window.filter(|_| !works && row.has_focus()) {
        GtkWindowExt::set_focus(&window, None::<&gtk::Widget>);
    }
}
