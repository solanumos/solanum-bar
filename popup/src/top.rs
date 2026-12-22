use solanum_common::look::gtk::prelude::*;
use solanum_common::look::gtk::{self, pango};
use solanum_common::look::{Frame, Row};

use crate::find::{classed, labels};

const LINES: i32 = 2;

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
    let column = row.child().and_downcast::<gtk::Box>();
    let Some((column, help)) = column.zip(classed::<gtk::Label>(row, "help")) else {
        return;
    };
    if let Some(text) = help.parent().and_downcast::<gtk::Box>() {
        text.remove(&help);
    }
    column.set_spacing(0);
    column.append(&help);
}

pub fn put(frame: &Frame, row: &Row) {
    dress(row);
    frame.top().add(row);
}

pub fn title(frame: &Frame, words: &str) -> Row {
    let row = Row::note(words, "");
    put(frame, &row);
    row
}
