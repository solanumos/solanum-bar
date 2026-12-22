use std::rc::Rc;

use solanum_common::bus::network::{Device, Lock, Network};
use solanum_common::look::gtk::prelude::*;
use solanum_common::look::{self, Row};
use solanum_common::status::Status;
use solanum_common::words::t;

use crate::feed::later;
use crate::find::say;
use crate::tool::{run, words};

use super::{Panel, WIFI};
use crate::shell::there;

const EDITOR: &str = "nm-connection-editor";

pub fn join(panel: &Rc<Panel>, device: &Device, network: &Network) {
    match network.lock {
        Lock::Open => with(panel, device, network, None),
        Lock::Password | Lock::Wpa3 => {
            let question = t("The password for %s", &[&network.ssid]);
            let (device, network) = (device.clone(), network.clone());
            let (weak, yes) = (Rc::downgrade(panel), t("Join", &[]));
            look::password_as(&panel.shell.window, &question, &yes, move |answer| {
                let panel = weak.upgrade();
                let password = answer.filter(|password| !password.is_empty());
                if let (Some(panel), Some(password)) = (panel, password) {
                    with(&panel, &device, &network, Some(password));
                }
            });
        }
        Lock::Enterprise if there(WIFI) => sign_in(panel, &network.ssid),
        Lock::Enterprise | Lock::Old => panel.shell.leave(EDITOR, &[]),
    }
}

fn with(panel: &Rc<Panel>, device: &Device, network: &Network, password: Option<String>) {
    let (device, network) = (device.clone(), network.clone());
    let ssid = network.ssid.clone();
    panel.act(&ssid, &t("Joining", &[]), move |nm| {
        nm.join(&device, &network, password.as_deref()).map(drop)
    });
}

pub fn hidden(panel: &Rc<Panel>) {
    let weak = Rc::downgrade(panel);
    let question = t("The hidden network's name, letter for letter", &[]);
    let next = t("Next", &[]);
    look::input_as(&panel.shell.window, &question, "", &next, move |name| {
        let name = name.filter(|name| !name.is_empty());
        let (Some(panel), Some(name)) = (weak.upgrade(), name) else {
            return;
        };
        let question = t(
            "The password for %s\nLeave it empty if it has none",
            &[&name],
        );
        let (weak, yes) = (Rc::downgrade(&panel), t("Join", &[]));
        look::password_as(&panel.shell.window, &question, &yes, move |password| {
            let (Some(panel), Some(password)) = (weak.upgrade(), password) else {
                return;
            };
            let args = words(&["hidden", &name]);
            through(
                &panel.hidden,
                t("Joining %s", &[&name]),
                args,
                password,
                || {},
            );
        });
    });
}

pub fn through(
    row: &Row,
    busy: String,
    args: Vec<String>,
    password: String,
    joined: impl FnOnce() + 'static,
) {
    say(row, Some(Status::Running), &busy);
    let row = row.clone();
    later(
        move || run(WIFI, &args, Some(password)),
        move |done| {
            let failed = done.as_ref().err();
            let words = failed.map_or("", String::as_str);
            say(&row, failed.map(|_| Status::Fail), words);
            if done.is_ok() {
                joined();
            }
        },
    );
}

pub fn sign_in(panel: &Rc<Panel>, name: &str) {
    let cable = name == "cable";
    let title = match cable {
        true => t("The cable", &[]),
        false => name.to_string(),
    };
    let (_, page) = panel.shell.view("sign-in", &title);
    let user = Row::text(&t("Username", &[]), "").help(&t("Enter keeps it", &[]));
    let methods = [("peap", "PEAP"), ("ttls", "TTLS")];
    let method = Row::choice(&t("Kind of sign-in", &[]), &methods, "peap");
    let safe = t(
        "It's really that network, and not another with its name",
        &[],
    );
    let proven = Row::toggle(&t("Check its certificate", &[]), true).help(&safe);
    let own = proven.downgrade();
    let proven = proven.on_change(move |value| {
        if let Some(row) = own.upgrade() {
            let risk = "Without it, another network with this name could read your password";
            let risk = t(risk, &[]);
            row.help(if value == "yes" { &safe } else { &risk });
        }
    });
    let join = Row::button(&t("Sign in with your password", &[]), "");
    for row in [&user, &method, &proven, &join] {
        page.add(row);
    }
    let (name, weak) = (name.to_string(), Rc::downgrade(panel));
    let own = join.downgrade();
    join.on_change(move |_| {
        let (Some(panel), Some(row)) = (weak.upgrade(), own.upgrade()) else {
            return;
        };
        let login = user.value();
        if login.is_empty() {
            let first = t("Type your username first, and press Enter", &[]);
            say(&row, Some(Status::Fail), &first);
            return;
        }
        let mut args = words(&["sign-in", &name, &login, &method.value()]);
        if proven.value() == "no" {
            args.push("unchecked".to_string());
        }
        let question = t("The password of %s", &[&login]);
        let (shell, yes) = (panel.shell.weak(), t("Sign in", &[]));
        look::password_as(&panel.shell.window, &question, &yes, move |password| {
            let password = password.filter(|password| !password.is_empty());
            if let Some(password) = password {
                let busy = t("Signing in as %s", &[&login]);
                through(&row, busy, args, password, move || {
                    if let Some(shell) = shell.upgrade() {
                        shell.back();
                    }
                });
            }
        });
    });
}
