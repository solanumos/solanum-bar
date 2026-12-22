mod calendars;
mod code;
mod feed;
mod files;
mod find;
mod graph;
mod items;
mod level;
mod others;
mod panels;
mod place;
mod pulse;
mod renderer;
mod shell;
mod tool;
mod top;

use std::cell::RefCell;
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::rc::Rc;

use solanum_common::look::gtk::prelude::*;
use solanum_common::look::gtk::{self, gio, glib};
use solanum_common::words::{self, t};
use solanum_common::{log, look};

use shell::Shell;

const ID: &str = "org.solanumos.Popup";
const READERS: &str = "GTK_A11Y";
const BUS_WAIT: i32 = 1000;

type Open = Rc<RefCell<Option<(String, Rc<Shell>)>>>;

fn usage() -> String {
    let names = panels::names().join("|");
    format!("usage: solanum-popup {names}")
}

fn readers_bus() -> bool {
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE);
    let name = "org.a11y.Bus";
    bus.is_ok_and(|bus| {
        bus.call_sync(
            Some(name),
            "/org/a11y/bus",
            name,
            "GetAddress",
            None,
            None,
            gio::DBusCallFlags::NONE,
            BUS_WAIT,
            gio::Cancellable::NONE,
        )
        .is_ok()
    })
}

fn without_readers() {
    if std::env::var_os(READERS).is_some() || readers_bus() {
        return;
    }
    let again = std::env::current_exe().map(|program| {
        Command::new(program)
            .args(std::env::args_os().skip(1))
            .env(READERS, "none")
            .exec()
    });
    log::warn(format_args!(
        "there's no accessibility bus, and the panel couldn't start without one: {}",
        again.unwrap_or_else(|error| error)
    ));
}

fn toggle(app: &gtk::Application, open: &Open, name: &str) {
    let before = open.take();
    let same = before.as_ref().is_some_and(|(old, shell)| {
        shell.close();
        old == name
    });
    let Some(build) = panels::find(name).filter(|_| !same) else {
        return;
    };
    let shell = Shell::open(app);
    shell.window.set_title(Some(&t("Panel", &[])));
    let weak = Rc::downgrade(open);
    shell.window.connect_destroy(move |window| {
        if let Some(open) = weak.upgrade() {
            let gone = open
                .borrow()
                .as_ref()
                .is_some_and(|(_, shell)| shell.window == *window);
            if gone {
                open.take();
            }
        }
    });
    build(&shell);
    others::watch(&shell);
    shell.window.present();
    open.replace(Some((name.to_string(), shell)));
}

fn main() -> glib::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [name] = args.as_slice() else {
        eprintln!("{}", usage());
        return glib::ExitCode::from(2);
    };
    if panels::find(name).is_none() {
        eprintln!("{}", usage());
        return glib::ExitCode::from(2);
    }
    log::start("popup");
    words::start("bar");
    without_readers();
    renderer::choose();
    let app = gtk::Application::builder()
        .application_id(ID)
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();
    look::start(&app, "popup");
    let open = Open::default();
    app.connect_command_line(move |app, line| {
        let args = line.arguments();
        let name = args.get(1).and_then(|name| name.to_str());
        if let Some(name) = name {
            toggle(app, &open, name);
        }
        0
    });
    app.run()
}
