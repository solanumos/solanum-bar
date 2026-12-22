use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use solanum_common::log;
use solanum_common::look::gtk::prelude::*;
use solanum_common::look::gtk::{self, cairo, glib};
use solanum_common::look::layer_shell::{KeyboardMode, LayerShell};
use solanum_common::look::{self, Frame, Layer, Page, Row};
use solanum_common::sway::Sway;
use solanum_common::words::t;

use crate::feed::{later, working};
use crate::find::{classed, labels, type_at_once, typed};
use crate::place::{Room, WIDTH};
use crate::renderer;

const PATIENCE: Duration = Duration::from_millis(250);
const DRAWN: u32 = 3;
const TALLEST: i32 = 760;
const CHROME: i32 = 120;
const UNSEEN: f64 = 0.01;
const BETWEEN: i32 = 4;
const PADDING: i32 = 16;
pub const SETTINGS: &str = "solanum-settings";

pub fn there(program: &str) -> bool {
    let folders = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&folders).any(|folder| folder.join(program).is_file())
}

pub struct Shell {
    pub window: gtk::ApplicationWindow,
    panel: gtk::Box,
    stack: gtk::Stack,
    views: RefCell<Vec<gtk::Widget>>,
    from: RefCell<Vec<Option<gtk::Widget>>>,
    frames: RefCell<Vec<Frame>>,
    room: Room,
    placed: Cell<bool>,
    tallest: Cell<i32>,
    others: RefCell<Vec<i64>>,
    hidden: Cell<bool>,
    bar: Cell<Option<cairo::RectangleInt>>,
}

impl Shell {
    pub fn open(app: &gtk::Application) -> Rc<Shell> {
        let window = gtk::ApplicationWindow::new(app);
        look::layer(&window, Layer::Overlay, None);
        window.add_css_class("popup");
        let stack = gtk::Stack::builder()
            .vhomogeneous(false)
            .hhomogeneous(true)
            .build();
        let panel = gtk::Box::new(gtk::Orientation::Vertical, 0);
        panel.add_css_class("panel");
        panel.set_size_request(WIDTH, -1);
        panel.set_opacity(UNSEEN);
        panel.append(&stack);
        window.set_child(Some(&panel));
        let shell = Rc::new(Shell {
            window,
            panel,
            stack,
            views: RefCell::default(),
            from: RefCell::default(),
            frames: RefCell::default(),
            room: Room::read().unwrap_or_default(),
            placed: Cell::new(false),
            tallest: Cell::new(TALLEST),
            others: RefCell::default(),
            hidden: Cell::new(false),
            bar: Cell::new(None),
        });
        shell.listen();
        shell
    }

    pub fn weak(self: &Rc<Self>) -> Weak<Shell> {
        Rc::downgrade(self)
    }

    fn listen(self: &Rc<Self>) {
        let pointer = gtk::EventControllerMotion::new();
        let weak = self.weak();
        pointer.connect_enter(move |_, x, y| {
            if let Some(shell) = weak.upgrade() {
                shell.place(Some((x, y)));
            }
        });
        self.window.add_controller(pointer);
        let weak = self.weak();
        self.window.connect_map(move |window| {
            let (weak, frames) = (weak.clone(), Cell::new(0));
            window.add_tick_callback(move |_, _| {
                frames.set(frames.get() + 1);
                if frames.get() < DRAWN {
                    return glib::ControlFlow::Continue;
                }
                let weak = weak.clone();
                glib::timeout_add_local_once(PATIENCE, move || {
                    if let Some(shell) = weak.upgrade() {
                        shell.place(None);
                    }
                });
                glib::ControlFlow::Break
            });
        });
        let weak = self.weak();
        self.window.connect_realize(move |window| {
            let weak = weak.clone();
            if let Some(clock) = window.frame_clock() {
                clock.connect_after_paint(move |_| {
                    if let Some(shell) = weak.upgrade() {
                        shell.hints();
                        shell.grow();
                    }
                });
            }
        });
        let click = gtk::GestureClick::builder().button(0).build();
        let weak = self.weak();
        click.connect_released(move |_, _, x, y| {
            if let Some(shell) = weak.upgrade() {
                shell.clicked(x, y);
            }
        });
        self.window.add_controller(click);
        let weak = self.weak();
        self.window.connect_close_request(move |_| {
            let back = weak.upgrade().is_some_and(|shell| shell.back());
            glib::Propagation::from(back)
        });
    }

    fn clicked(&self, x: f64, y: f64) {
        let inside = self.panel.compute_bounds(&self.window).is_some_and(|area| {
            area.contains_point(&gtk::graphene::Point::new(x as f32, y as f32))
        });
        if !inside {
            self.close();
        }
    }

    fn place(&self, pointer: Option<(f64, f64)>) {
        if self.placed.replace(true) {
            return;
        }
        let spot = self.room.spot(pointer);
        self.room.put(&self.panel, spot);
        self.tallest.set(TALLEST.min(self.room.tallest(spot)));
        self.panel.set_opacity(1.0);
        self.bar.set(Some(self.room.bar(spot)));
        self.reach();
    }

    fn reach(&self) {
        let (Some(surface), Some(bar)) = (self.window.surface(), self.bar.get()) else {
            return;
        };
        let whole = cairo::RectangleInt::new(0, 0, self.room.width, self.room.height);
        let region = match self.others.borrow().is_empty() {
            true => cairo::Region::create_rectangle(&whole),
            false => {
                let area = self.panel.compute_bounds(&self.window);
                let area = area.unwrap_or_else(gtk::graphene::Rect::zero);
                cairo::Region::create_rectangle(&cairo::RectangleInt::new(
                    area.x() as i32,
                    area.y() as i32,
                    area.width() as i32,
                    area.height() as i32,
                ))
            }
        };
        if region.subtract_rectangle(&bar).is_ok() {
            surface.set_input_region(&region);
        }
    }

    pub fn hide(&self) {
        self.hidden.set(true);
        self.window.set_visible(false);
    }

    pub fn make_way(&self, id: i64) {
        if self.hidden.get() {
            return;
        }
        if !working() {
            self.close();
            return;
        }
        self.others.borrow_mut().push(id);
        self.window.set_keyboard_mode(KeyboardMode::OnDemand);
        self.reach();
        later(
            move || Sway::connect()?.run(&format!("[con_id={id}] focus")),
            |done| {
                if let Err(error) = done {
                    log::warn(format_args!("the other window has no focus: {error}"));
                }
            },
        );
    }

    pub fn come_back(&self, id: i64) {
        self.others.borrow_mut().retain(|other| *other != id);
        if self.others.borrow().is_empty() {
            self.window.set_keyboard_mode(KeyboardMode::Exclusive);
            self.reach();
        }
    }

    fn hints(&self) {
        let frames = self.frames.borrow();
        let strip = frames
            .last()
            .and_then(|frame| classed::<gtk::FlowBox>(frame.widget(), "hints"));
        let Some(strip) = strip.filter(|strip| strip.width() > 0) else {
            return;
        };
        let close = t("close", &[]);
        labels(&strip, &|label| {
            if frames.len() > 1 && label.text() == close {
                label.set_text(&t("back", &[]));
            }
        });
        let children = std::iter::successors(strip.first_child(), |one| one.next_sibling());
        let mut tops: Vec<i32> = Vec::new();
        let mut tall = 0;
        for child in children {
            let top = child.compute_bounds(&strip).map(|area| area.y() as i32);
            tops.extend(top.filter(|top| !tops.contains(top)));
            tall = tall.max(child.measure(gtk::Orientation::Vertical, -1).1);
        }
        let lines = i32::try_from(tops.len()).unwrap_or(1).max(1);
        let need = lines * tall + (lines - 1) * BETWEEN + PADDING;
        if strip.height_request() != need {
            strip.set_size_request(-1, need);
        }
    }

    fn grow(&self) {
        let frames = self.frames.borrow();
        let frame = frames.last();
        let sections = frame.and_then(|one| classed::<gtk::Box>(one.widget(), "sections"));
        let Some(sections) = sections.filter(|sections| sections.width() > 0) else {
            return;
        };
        let view = sections.ancestor(gtk::ScrolledWindow::static_type());
        let Some(view) = view.and_downcast::<gtk::ScrolledWindow>() else {
            return;
        };
        let (_, need, _, _) = sections.measure(gtk::Orientation::Vertical, sections.width());
        let most = (self.tallest.get() - CHROME).max(CHROME);
        let need = need.clamp(1, most);
        if view.min_content_height() != need {
            view.set_max_content_height(-1);
            view.set_min_content_height(need);
            view.set_max_content_height(need);
        }
    }

    fn fit(&self, frame: &Frame) {
        let room = frame.widget().last_child();
        if let Some(room) = room.and_downcast::<gtk::ScrolledWindow>() {
            room.set_propagate_natural_width(false);
            room.set_propagate_natural_height(true);
            room.set_min_content_width(WIDTH);
        }
    }

    pub fn frame(&self) -> Frame {
        let frame = Frame::without_sidebar();
        self.fit(&frame);
        self.from
            .borrow_mut()
            .push(gtk::prelude::RootExt::focus(&self.window));
        if let Some(search) = typed::<gtk::SearchEntry>(frame.widget()) {
            type_at_once(&search);
        }
        self.stack.add_child(frame.widget());
        self.stack.set_visible_child(frame.widget());
        self.views
            .borrow_mut()
            .push(frame.widget().clone().upcast());
        self.frames.borrow_mut().push(frame.clone());
        frame
    }

    pub fn view(self: &Rc<Self>, id: &str, title: &str) -> (Frame, Page) {
        let frame = self.frame();
        frame.widget().add_css_class("inner");
        let page = frame.page(id, title, "");
        let weak = self.weak();
        let back = Row::button(title, &t("Back", &[])).on_change(move |_| {
            if let Some(shell) = weak.upgrade() {
                shell.back();
            }
        });
        page.add(&back);
        back.grab_focus();
        (frame, page)
    }

    pub fn back(&self) -> bool {
        if self.views.borrow().len() < 2 {
            return false;
        }
        let last = self.views.borrow_mut().pop();
        self.frames.borrow_mut().pop();
        let from = self.from.borrow_mut().pop().flatten();
        if let Some(before) = self.views.borrow().last() {
            self.stack.set_visible_child(before);
            if !from.is_some_and(|row| row.is_ancestor(before) && row.grab_focus()) {
                before.child_focus(gtk::DirectionType::TabForward);
            }
        }
        if let Some(last) = last {
            self.stack.remove(&last);
        }
        true
    }

    pub fn close(&self) {
        self.window.destroy();
    }

    pub fn section(page: &Page, heading: &str) -> Row {
        page.heading(heading);
        let anchor = Row::note("", "");
        anchor.set_visible(false);
        page.add(&anchor);
        anchor
    }

    pub fn more(self: &Rc<Self>, page: &Page, settings: &'static str, app: &'static str) {
        let weak = self.weak();
        let row = Row::button(&t("Everything else", &[]), &t("Settings", &[]));
        page.add(&row.on_change(move |_| {
            let Some(shell) = weak.upgrade() else {
                return;
            };
            match there(SETTINGS) {
                true => shell.leave(SETTINGS, &["open", settings]),
                false => shell.leave(app, &[]),
            }
        }));
    }

    pub fn leave(&self, program: &str, args: &[&str]) {
        if let Err(error) = renderer::detach(program, args) {
            let words = t("%s didn't start: %s", &[&program, &error]);
            look::choose(&self.window, &words, &[], |_| {});
            return;
        }
        self.close();
    }
}
