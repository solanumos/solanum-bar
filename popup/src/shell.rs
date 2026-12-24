use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use solanum_common::log;
use solanum_common::look::gtk::prelude::*;
use solanum_common::look::gtk::{self, cairo, gdk, glib};
use solanum_common::look::layer_shell::{KeyboardMode, LayerShell};
use solanum_common::look::{self, Frame, Layer, Page, Row};
use solanum_common::sway::Sway;
use solanum_common::words::t;

use crate::feed::{Teller, later, stream, working};
use crate::find::{classed, rows, takes_keys, type_at_once, typed};
use crate::place::{Room, WIDTH};
use crate::{renderer, top};

const PATIENCE: Duration = Duration::from_millis(250);
const DRAWN: u32 = 3;
const TALLEST: i32 = 760;
const LEAST: i32 = 120;
const EDGES: i32 = 4;
const UNSEEN: f64 = 0.01;
pub const SETTINGS: &str = "solanum-settings";

type Origin = (gtk::Widget, String);
type End = Box<dyn FnOnce()>;

pub fn there(program: &str) -> bool {
    let folders = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&folders).any(|folder| folder.join(program).is_file())
}

pub struct Shell {
    pub window: gtk::ApplicationWindow,
    panel: gtk::Box,
    stack: gtk::Stack,
    views: RefCell<Vec<gtk::Widget>>,
    from: RefCell<Vec<Option<Origin>>>,
    frames: RefCell<Vec<Frame>>,
    room: Room,
    placed: Cell<bool>,
    tallest: Cell<i32>,
    others: RefCell<Vec<i64>>,
    hidden: Cell<bool>,
    bar: Cell<Option<cairo::RectangleInt>>,
    ends: RefCell<Vec<End>>,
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
        panel.set_size_request(WIDTH + EDGES, -1);
        panel.set_opacity(UNSEEN);
        panel.set_can_target(false);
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
            ends: RefCell::default(),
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
        let keys = gtk::EventControllerKey::new();
        let weak = self.weak();
        keys.connect_key_pressed(move |_, key, _, _| {
            let shell = weak.upgrade().filter(|_| key == gdk::Key::Escape);
            if let Some(shell) = &shell {
                shell.window.close();
            }
            glib::Propagation::from(shell.is_some())
        });
        self.window.add_controller(keys);
        let weak = self.weak();
        self.window.connect_close_request(move |_| {
            let shell = weak.upgrade();
            let back = shell.as_ref().is_some_and(|shell| shell.back());
            if let Some(shell) = shell.filter(|_| !back) {
                shell.end();
            }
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
        self.panel.set_can_target(true);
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

    fn grow(&self) {
        let frames = self.frames.borrow();
        let part = |class| {
            let frame = frames.last()?;
            let part = classed::<gtk::Box>(frame.widget(), class);
            part.filter(|part| part.width() > 0)
        };
        let Some((content, sections)) = part("content").zip(part("sections")) else {
            return;
        };
        let view = sections.ancestor(gtk::ScrolledWindow::static_type());
        let Some(view) = view.and_downcast::<gtk::ScrolledWindow>() else {
            return;
        };
        let tall = |widget: &gtk::Widget| {
            let size = widget.measure(gtk::Orientation::Vertical, widget.width());
            size.1
        };
        let around = tall(content.upcast_ref()) - tall(view.upcast_ref()) + EDGES;
        let most = (self.tallest.get() - around).max(LEAST);
        let need = tall(sections.upcast_ref()).clamp(0, most);
        view.set_vscrollbar_policy(match need {
            0 => gtk::PolicyType::Never,
            _ => gtk::PolicyType::Automatic,
        });
        if view.min_content_height() != need {
            view.set_max_content_height(-1);
            view.set_min_content_height(need);
            view.set_max_content_height(need);
        }
    }

    fn fit(&self, frame: &Frame) {
        let room = frame.widget().last_child();
        if let Some(room) = room.and_downcast::<gtk::ScrolledWindow>() {
            room.set_hscrollbar_policy(gtk::PolicyType::Never);
            room.set_propagate_natural_width(false);
            room.set_propagate_natural_height(true);
            room.set_min_content_width(WIDTH);
        }
    }

    pub fn frame(&self) -> Frame {
        let frame = Frame::for_panel();
        self.fit(&frame);
        let focus = gtk::prelude::RootExt::focus(&self.window);
        self.from.borrow_mut().push(focus.map(|focus| {
            let row = focus.downcast_ref::<Row>().cloned();
            let row = row.or_else(|| focus.ancestor(Row::static_type()).and_downcast());
            (focus, row.map_or(String::new(), |row| row.label()))
        }));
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

    pub fn view(self: &Rc<Self>, id: &str, title: &str) -> (Row, Page) {
        let frame = self.frame();
        let weak = self.weak();
        let back = Row::button(title, &t("Back", &[])).on_change(move |_| {
            if let Some(shell) = weak.upgrade() {
                shell.back();
            }
        });
        top::put(&frame, &back);
        let page = frame.page(id, title, "");
        back.grab_focus();
        (back, page)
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
            if !self.land(before, from) {
                before.child_focus(gtk::DirectionType::TabForward);
            }
        }
        if let Some(last) = last {
            self.stack.remove(&last);
        }
        true
    }

    fn land(&self, before: &gtk::Widget, from: Option<Origin>) -> bool {
        let (focus, label) = from.unzip();
        if focus.is_some_and(|focus| focus.is_ancestor(before) && focus.grab_focus()) {
            return true;
        }
        let under = classed::<gtk::Box>(before, "sections");
        let mut under = under.map_or(Vec::new(), |sections| rows(&sections));
        under.retain(takes_keys);
        let same = under.iter().find(|row| Some(row.label()) == label);
        same.or(under.first()).is_some_and(|row| row.grab_focus())
    }

    pub fn close(&self) {
        self.end();
        self.window.destroy();
    }

    fn end(&self) {
        for act in self.ends.take() {
            act();
        }
    }

    pub fn at_the_end(&self, act: impl FnOnce() + 'static) {
        self.ends.borrow_mut().push(Box::new(act));
    }

    pub fn feed<T: Send + 'static>(
        &self,
        read: impl FnOnce(Teller<T>) + Send + 'static,
        show: impl Fn(T) + 'static,
    ) {
        let stream = stream(read, show);
        self.at_the_end(move || stream.abort());
    }

    pub fn section(page: &Page, heading: &str) -> Row {
        page.heading(heading);
        let anchor = Row::note("", "");
        anchor.set_visible(false);
        page.add(&anchor);
        anchor
    }

    pub fn more(self: &Rc<Self>, page: &Page, settings: &'static str, app: &'static str) -> Row {
        let weak = self.weak();
        page.heading("");
        let row = Row::button(&t("Settings", &[]), "").on_change(move |_| {
            let Some(shell) = weak.upgrade() else {
                return;
            };
            match there(SETTINGS) {
                true => shell.leave(SETTINGS, &["open", settings]),
                false => shell.leave(app, &[]),
            }
        });
        page.add(&row);
        row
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
