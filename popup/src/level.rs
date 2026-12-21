use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use solanum_common::log;
use solanum_common::look::Row;
use solanum_common::look::gtk::prelude::*;
use solanum_common::look::gtk::{self, gdk};

use crate::feed::later;
use crate::find::typed;
use crate::tool::run;

const HELD: Duration = Duration::from_millis(700);

type Words = Rc<dyn Fn(i32) -> Vec<String>>;

pub struct Level {
    pub row: Row,
    program: &'static str,
    scale: Option<gtk::Scale>,
    quiet: Cell<bool>,
    touched: Cell<Option<Instant>>,
    sending: Cell<bool>,
    next: RefCell<Option<i32>>,
    words: Words,
}

impl Level {
    pub fn new(
        row: Row,
        program: &'static str,
        words: impl Fn(i32) -> Vec<String> + 'static,
    ) -> Rc<Level> {
        let level = Rc::new(Level {
            scale: typed::<gtk::Scale>(&row),
            row,
            program,
            quiet: Cell::new(false),
            touched: Cell::new(None),
            sending: Cell::new(false),
            next: RefCell::default(),
            words: Rc::new(words),
        });
        if let Some(scale) = &level.scale {
            let weak = Rc::downgrade(&level);
            scale.connect_value_changed(move |scale| {
                if let Some(level) = weak.upgrade().filter(|level| !level.quiet.get()) {
                    level.slid(scale.value().round() as i32);
                }
            });
        }
        level
    }

    fn slid(self: &Rc<Self>, value: i32) {
        self.touched.set(Some(Instant::now()));
        if self.sending.replace(true) {
            self.next.replace(Some(value));
            return;
        }
        self.send(value);
    }

    fn send(self: &Rc<Self>, value: i32) {
        let (program, words) = (self.program, (self.words)(value));
        let level = self.clone();
        later(
            move || run(program, &words, None),
            move |done| {
                if let Err(why) = done {
                    log::warn(format_args!("{} stays as it was: {why}", level.row.label()));
                }
                match level.next.take() {
                    Some(value) => level.send(value),
                    None => level.sending.set(false),
                }
            },
        );
    }

    fn held(&self) -> bool {
        let pressed = self.scale.as_ref().is_some_and(|scale| {
            let display = scale.display();
            let pointer = display.default_seat().and_then(|seat| seat.pointer());
            let buttons = pointer.map(|pointer| pointer.modifier_state());
            buttons.is_some_and(|state| state.contains(gdk::ModifierType::BUTTON1_MASK))
        });
        let touched = self.touched.get();
        pressed || self.sending.get() || touched.is_some_and(|at| at.elapsed() < HELD)
    }

    pub fn show(&self, value: i32) {
        if self.held() || self.row.value() == value.to_string() {
            return;
        }
        self.quiet.set(true);
        self.row.set(&value.to_string());
        self.quiet.set(false);
    }
}
