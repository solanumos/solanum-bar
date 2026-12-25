use std::net::Ipv4Addr;
use std::rc::Rc;

use serde_json::Value;
use solanum_common::look::gtk::prelude::*;
use solanum_common::look::{self, Page, Row};
use solanum_common::status::Status;
use solanum_common::words::t;

use super::{Panel, WIFI, join, safety};
use crate::code;
use crate::feed::later;
use crate::find::say;
use crate::items::Act;
use crate::shell::{Shell, there};
use crate::tool::{json, json_within, keep, run, words};

const TRUST: &str = "solanum-trust";
const CHECKING: u64 = 30;
const METERED: &str = "On a metered network the automatic updates wait";
const PRIVATE: &str = "Fixed and changing hide the Wi-Fi card's own address from the network";
const ADDRESS: &str = "Such as 192.168.1.50/24. Empty takes the network's own";
const ROUTER: &str = "Such as 192.168.1.1";
const NAMES: &str = "Such as 9.9.9.9, 1.1.1.1, or nothing for the network's own";
const DOMAINS: &str = "Short names are looked up inside these";
const PRIORITY: &str = "With several in range, the highest is joined";
const SHARE: &str = "A phone's camera joins from this code. It holds the password, so show it only to people you'd tell";

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

fn texts(value: &Value) -> String {
    let all = value.as_array().into_iter().flatten();
    let all: Vec<&str> = all.filter_map(Value::as_str).collect();
    all.join(", ")
}

fn yes(value: &Value) -> bool {
    value == true
}

pub fn open(panel: &Rc<Panel>, ssid: &str) {
    let news = panel.news.borrow().clone();
    let saved = news.saved(ssid).cloned();
    let (_, page) = panel.shell.view("details", ssid);
    if let Some(saved) = saved.filter(|_| there(WIFI)) {
        read(panel, &page, &saved.uuid, None);
        return;
    }
    if let Some(network) = news.network(ssid) {
        let item = news.item(network);
        page.add(&Row::note(
            &t("Signal", &[]),
            &format!("{}%", network.strength),
        ));
        let safety = t(safety(network.lock), &[]);
        page.add(&Row::note(&t("Security", &[]), &safety));
        let (weak, ssid) = (Rc::downgrade(panel), ssid.to_string());
        page.add(&Row::button(&item.press, "").on_change(move |_| {
            if let Some(panel) = weak.upgrade() {
                panel.shell.back();
                panel.press(&ssid, Act::First);
            }
        }));
    }
}

pub fn cable(panel: &Rc<Panel>, port: &str) {
    let id = panel.news.borrow().profile(port);
    let (_, page) = panel.shell.view("details", &t("The cable", &[]));
    read(panel, &page, id.as_deref().unwrap_or("cable"), Some(port));
}

fn read(panel: &Rc<Panel>, page: &Page, id: &str, port: Option<&str>) {
    let (panel, page, id) = (panel.clone(), page.clone(), id.to_string());
    let port = port.map(str::to_string);
    later(
        move || json(WIFI, &["details", &id, "--json"]),
        move |found| match found {
            Ok(about) => {
                show(&panel, &page, &about);
                if let Some(port) = port {
                    page.add(&Row::note(&t("Port", &[]), &port));
                }
            }
            Err(why) => page.add(&Row::note(&why, "")),
        },
    );
}

fn setting(page: &Page, id: &str, key: &'static str, row: Row, help: &'static str, none: &str) {
    let help = match help {
        "" => String::new(),
        help => t(help, &[]),
    };
    let (own, id, none) = (row.downgrade(), id.to_string(), none.to_string());
    let shown = help.clone();
    let row = row.help(&help).on_change(move |value| {
        if let Some(row) = own.upgrade() {
            let value = match value.trim() {
                "" => none.as_str(),
                value => value,
            };
            keep(&row, &shown, WIFI, words(&["set", &id, key, value]));
        }
    });
    page.add(&row);
}

fn place(page: &Page, id: &str, about: &Value) {
    let address = Row::text(&t("Address", &[]), &text(&about["address"])).help(&t(ADDRESS, &[]));
    let router = Row::text(&t("Router", &[]), &text(&about["router"])).help(&t(ROUTER, &[]));
    for row in [&address, &router] {
        page.add(row);
        let [own, first, second] = [row, &address, &router].map(|row| row.downgrade());
        let id = id.to_string();
        row.clone().on_change(move |_| {
            let rows = (own.upgrade(), first.upgrade(), second.upgrade());
            if let (Some(own), Some(address), Some(router)) = rows {
                move_to(&id, &own, address, router);
            }
        });
    }
}

fn elsewhere(place: &str, router: &str) -> bool {
    let Some((address, prefix)) = place.split_once('/') else {
        return false;
    };
    let (Ok(address), Ok(router)) = (address.parse::<Ipv4Addr>(), router.parse::<Ipv4Addr>())
    else {
        return false;
    };
    let Ok(prefix @ 1..=32) = prefix.parse::<u32>() else {
        return false;
    };
    (u32::from(address) ^ u32::from(router)) >> (32 - prefix) != 0
}

fn move_to(id: &str, row: &Row, address: Row, router: Row) {
    let [place, way] = [&address, &router].map(|row| row.value().trim().to_string());
    if place.is_empty() && !way.is_empty() && *row == router {
        let first = t("Give the address first", &[]);
        say(row, Some(Status::Fail), &first);
        return;
    }
    if place.is_empty() {
        router.set("");
    }
    if *row == address && elsewhere(&place, &way) {
        say(&address, None, &t(ADDRESS, &[]));
        let both = t("Give the router of this network too", &[]);
        say(&router, Some(Status::Fail), &both);
        return;
    }
    let args = match (place.as_str(), way.as_str()) {
        ("", _) => words(&["set", id, "address", "auto"]),
        (place, "") => words(&["set", id, "address", place]),
        (place, way) => words(&["set", id, "address", place, way]),
    };
    let row = row.clone();
    later(
        move || run(WIFI, &args, None),
        move |done| match done {
            Ok(()) => {
                say(&address, None, &t(ADDRESS, &[]));
                say(&router, None, &t(ROUTER, &[]));
            }
            Err(why) => say(&row, Some(Status::Fail), &why),
        },
    );
}

fn show(panel: &Rc<Panel>, page: &Page, about: &Value) {
    let id = text(&about["id"]);
    let wifi = about["kind"] == "wifi";
    if yes(&about["active"]) && there(TRUST) {
        trust(page);
    }
    let auto = Row::toggle(&t("Join by itself", &[]), yes(&about["auto"]));
    setting(page, &id, "auto", auto, "", "no");
    if wifi {
        sharing(panel, page, about, &id);
    }
    let metered = [
        ("auto", t("The network says", &[])),
        ("on", t("On", &[])),
        ("off", t("Off", &[])),
    ];
    let metered: Vec<(&str, &str)> = metered.iter().map(|(a, b)| (*a, b.as_str())).collect();
    let metered = Row::choice(&t("Metered", &[]), &metered, &text(&about["metered"]));
    setting(page, &id, "metered", metered, METERED, "auto");
    if wifi {
        let private = [
            ("off", t("Off", &[])),
            ("fixed", t("Fixed", &[])),
            ("changing", t("Changing", &[])),
        ];
        let private: Vec<(&str, &str)> = private.iter().map(|(a, b)| (*a, b.as_str())).collect();
        let now = text(&about["private"]);
        let row = Row::choice(&t("Private address", &[]), &private, &now);
        setting(page, &id, "private", row, PRIVATE, "off");
        let number = about["priority"].as_i64().unwrap_or(0).to_string();
        let row = Row::text(&t("Priority", &[]), &number);
        setting(page, &id, "priority", row, PRIORITY, "0");
    }
    place(page, &id, about);
    let row = Row::text(&t("DNS servers", &[]), &texts(&about["dns"]));
    setting(page, &id, "dns", row, NAMES, "auto");
    let row = Row::text(&t("Search domains", &[]), &texts(&about["search"]));
    setting(page, &id, "search", row, DOMAINS, "none");
    match wifi {
        true => forget(panel, page, &id, &text(&about["name"])),
        false => login(panel, page, &text(&about["login"])),
    }
    page.heading(&t("Now", &[]));
    for fact in about["facts"].as_array().into_iter().flatten() {
        page.add(&Row::note(&text(&fact["label"]), &text(&fact["value"])));
    }
}

fn trust(page: &Page) {
    let row = Row::toggle(&t("Trust this network", &[]), false);
    row.set_sensitive(false);
    let own = row.downgrade();
    let row = row.on_change(move |value| {
        if let Some(row) = own.upgrade() {
            let help = trusting(value == "yes");
            keep(&row, &help, TRUST, words(&["set", value]));
        }
    });
    page.add(&row);
    later(
        || json(TRUST, &["--json"]),
        move |found| {
            let Ok(found) = found else {
                return;
            };
            let on = yes(&found["trusted"]);
            row.set(if on { "yes" } else { "no" });
            row.set_sensitive(on || yes(&found["trustable"]));
            let why = text(&found["why"]);
            row.clone()
                .help(&if why.is_empty() { trusting(on) } else { why });
        },
    );
}

fn trusting(on: bool) -> String {
    let words = match on {
        true => "LocalSend, KDE Connect and what you share can be reached on it",
        false => "LocalSend, KDE Connect and what you share can't be reached on it",
    };
    t(words, &[])
}

fn sharing(panel: &Rc<Panel>, page: &Page, about: &Value, id: &str) {
    if !yes(&about["shareable"]) {
        return;
    }
    let (weak, id, name) = (panel.shell.weak(), id.to_string(), text(&about["name"]));
    let row = Row::button(&t("Share with a code", &[]), "");
    page.add(&row.on_change(move |_| {
        let Some(shell) = weak.upgrade() else {
            return;
        };
        let (_, page) = shell.view("code", &name);
        let id = id.clone();
        later(
            move || json(WIFI, &["code", &id, "--json"]),
            move |found| match found {
                Ok(found) => {
                    let rows = found["code"].as_array().into_iter().flatten();
                    page.add(&Row::note(&t(SHARE, &[]), ""));
                    page.append(&code::draw(rows.map(text).collect()));
                }
                Err(why) => page.add(&Row::note(&why, "")),
            },
        );
    }));
}

fn forget(panel: &Rc<Panel>, page: &Page, id: &str, name: &str) {
    let row = Row::button(&t("Forget this network", &[]), "");
    let (weak, own) = (panel.shell.weak(), row.downgrade());
    let (id, name) = (id.to_string(), name.to_string());
    page.add(&row.on_change(move |_| {
        let (Some(shell), Some(row)) = (weak.upgrade(), own.upgrade()) else {
            return;
        };
        let question = t("Forget %s? Its password goes too.", &[&name]);
        let (id, window) = (id.clone(), shell.window.clone());
        look::choose(&window, &question, &[&t("Forget", &[])], move |answer| {
            if answer.is_none() {
                return;
            }
            let args = words(&["forget", &id]);
            later(
                move || run(WIFI, &args, None),
                move |done| match done {
                    Ok(()) => {
                        shell.back();
                    }
                    Err(why) => say(&row, Some(Status::Fail), &why),
                },
            );
        });
    }));
}

fn login(panel: &Rc<Panel>, page: &Page, user: &str) {
    let weak = Rc::downgrade(panel);
    if user.is_empty() {
        let row = Row::button(&t("Sign in with a username", &[]), "");
        page.add(&row.on_change(move |_| {
            if let Some(panel) = weak.upgrade() {
                join::sign_in(&panel, "cable");
            }
        }));
        return;
    }
    let row = Row::button(&t("Signs in as %s", &[&user]), &t("Stop", &[]));
    let own = row.downgrade();
    page.add(&row.on_change(move |_| {
        if let Some(row) = own.upgrade() {
            let done = t("The cable doesn't sign in any more", &[]);
            keep(&row, &done, WIFI, words(&["sign-out"]));
        }
    }));
}

pub fn check(shell: &Rc<Shell>) {
    let (_, page) = shell.view("check", &t("The connection", &[]));
    let busy = Row::note(&t("Checking", &[]), "");
    busy.status(Some(Status::Running));
    page.add(&busy);
    later(
        || json_within(CHECKING, WIFI, &["check", "--json"]),
        move |found| {
            page.remove(&busy);
            let found = match found {
                Ok(found) => found,
                Err(why) => return page.add(&Row::note(&why, "")),
            };
            for one in found["findings"].as_array().into_iter().flatten() {
                let row = Row::note(&text(&one["text"]), "").help(&text(&one["fix"]));
                row.status(Some(match one["status"].as_str() {
                    Some("pass") => Status::Pass,
                    Some("warn") => Status::Warn,
                    Some("fail") => Status::Fail,
                    _ => Status::NotRun,
                }));
                page.add(&row);
            }
        },
    );
}
