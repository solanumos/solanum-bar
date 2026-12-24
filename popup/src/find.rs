use solanum_common::look::Row;
use solanum_common::look::gtk;
use solanum_common::look::gtk::prelude::*;
use solanum_common::status::Status;

fn children(widget: &gtk::Widget) -> impl Iterator<Item = gtk::Widget> {
    std::iter::successors(widget.first_child(), |child| child.next_sibling())
}

pub fn classed<T: IsA<gtk::Widget>>(widget: &impl IsA<gtk::Widget>, class: &str) -> Option<T> {
    let widget = widget.upcast_ref::<gtk::Widget>();
    let found = widget.downcast_ref::<T>();
    if let Some(found) = found.filter(|found| found.has_css_class(class)) {
        return Some(found.clone());
    }
    children(widget).find_map(|child| classed(&child, class))
}

pub fn typed<T: IsA<gtk::Widget>>(widget: &impl IsA<gtk::Widget>) -> Option<T> {
    let widget = widget.upcast_ref::<gtk::Widget>();
    if let Some(found) = widget.downcast_ref::<T>() {
        return Some(found.clone());
    }
    children(widget).find_map(|child| typed(&child))
}

pub fn labels(widget: &impl IsA<gtk::Widget>, act: &impl Fn(&gtk::Label)) {
    let widget = widget.upcast_ref::<gtk::Widget>();
    if let Some(label) = widget.downcast_ref::<gtk::Label>() {
        act(label);
    }
    for child in children(widget) {
        labels(&child, act);
    }
}

pub fn rows(widget: &impl IsA<gtk::Widget>) -> Vec<Row> {
    let widget = widget.upcast_ref::<gtk::Widget>();
    match widget.downcast_ref::<Row>() {
        Some(row) => vec![row.clone()],
        None => children(widget).flat_map(|child| rows(&child)).collect(),
    }
}

pub fn takes_keys(row: &Row) -> bool {
    row.get_visible() && row.is_sensitive() && row.is_focusable()
}

pub fn say(row: &Row, status: Option<Status>, words: &str) {
    row.clone().help(words).status(status);
}

pub fn usual(row: &Row, words: &str) {
    if !row.has_css_class("critical") {
        row.clone().help(words);
    }
}

pub fn type_at_once(search: &gtk::SearchEntry) {
    search.connect_changed(|search| {
        let focus = search.root().and_then(|root| root.focus());
        let inside = focus.is_some_and(|focus| focus.is_ancestor(search));
        if !search.text().is_empty() && !inside {
            search.grab_focus();
            search.set_position(-1);
        }
    });
}
