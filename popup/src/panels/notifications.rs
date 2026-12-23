use std::rc::Rc;
use std::time::{Duration, SystemTime};

use serde_json::Value;
use solanum_common::bus::Bus;
use solanum_common::bus::dunst::{Dunst, Note, Urgency};
use solanum_common::log;
use solanum_common::look::Row;
use solanum_common::look::gtk::pango;
use solanum_common::look::gtk::prelude::*;
use solanum_common::run::Limit;
use solanum_common::words::t;

use crate::feed::{follow, later};
use crate::items::{Item, Items};
use crate::shell::Shell;
use crate::top;

const DUNSTCTL: &str = "dunstctl";
const QUIET: &str = "do-not-disturb";
const ASKING: u64 = 5;
const EVERY: Duration = Duration::from_secs(5);
const SERVICE: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
const COMMANDS: &str = "org.dunstproject.cmd0";
const LONGEST: usize = 240;
const MOST: usize = 50;

struct News {
    quiet: Option<bool>,
    notes: Option<Vec<Note>>,
}

fn command(args: &[&str]) -> bool {
    let done = Limit::secs(ASKING).capture(DUNSTCTL, args);
    let worked = done.as_ref().is_ok_and(|output| output.ok());
    if !worked {
        log::warn(format_args!("dunstctl {} didn't work", args.join(" ")));
    }
    worked
}

fn quiet() -> Option<bool> {
    let output = Limit::secs(ASKING).capture(DUNSTCTL, &["rules", "--json"]);
    let output = output.ok().filter(|output| output.ok())?;
    let all: Value = serde_json::from_slice(&output.stdout).ok()?;
    let mut rules = all["data"].as_array()?.iter().flat_map(Value::as_array);
    let rule = rules.find_map(|rules| {
        rules
            .iter()
            .find(|rule| rule["name"]["data"] == QUIET)
            .cloned()
    })?;
    rule["enabled"]["data"].as_bool()
}

fn read(bus: Option<&Bus>) -> News {
    News {
        quiet: quiet(),
        notes: bus.and_then(|bus| Dunst::new(bus).history().ok()),
    }
}

fn plain(text: &str) -> String {
    let parsed = pango::parse_markup(text, '\0');
    let text = parsed.map_or(text.to_string(), |(_, text, _)| text.to_string());
    let text = text.trim();
    match text.char_indices().nth(LONGEST) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

fn ago(at: SystemTime) -> String {
    let minutes = at.elapsed().unwrap_or_default().as_secs() / 60;
    match minutes {
        0 => t("just now", &[]),
        1..60 => t("%d min ago", &[&minutes]),
        60..1440 => t("%d h ago", &[&(minutes / 60)]),
        _ => t("%d days ago", &[&(minutes / 1440)]),
    }
}

fn item(note: &Note) -> Item {
    let from = match note.app.as_str() {
        "" => ago(note.at),
        app => t("%s, %s", &[&app, &ago(note.at)]),
    };
    let body = plain(&note.body);
    let help = match body.as_str() {
        "" => from,
        body => format!("{body}\n{from}"),
    };
    let label = plain(&note.summary);
    Item {
        id: note.id.to_string(),
        label: if label.is_empty() {
            note.app.clone()
        } else {
            label
        },
        word: match note.urgency {
            Urgency::Critical => t("Urgent", &[]),
            _ => String::new(),
        },
        help,
        figure: String::new(),
        press: t("Dismiss", &[]),
        more: false,
        on: false,
    }
}

fn dismiss(id: &str) {
    let Ok(id) = id.parse::<u32>() else {
        return;
    };
    later(
        move || {
            let bus = Bus::session()?;
            bus.call::<_, ()>(
                SERVICE,
                PATH,
                COMMANDS,
                "NotificationRemoveFromHistory",
                &(id,),
            )
        },
        |done: std::io::Result<()>| {
            if let Err(error) = done {
                log::warn(format_args!("the notification stays: {error}"));
            }
        },
    );
}

pub fn build(shell: &Rc<Shell>) {
    let frame = shell.frame();
    let words = t("Notifications", &[]);
    let title = top::title(&frame, &words);
    let page = frame.page("notifications", &words, "");
    let disturb = Row::toggle(&t("Do not disturb", &[]), false).on_change(|value| {
        let word = if value == "yes" { "enable" } else { "disable" };
        later(move || command(&["rule", QUIET, word]), |_| {});
    });
    page.add(&disturb);
    let items = Items::new(&frame, &page, &disturb, |id, _| dismiss(id));
    let clear = Row::button(&t("Clear them all", &[]), "");
    let clear = clear.on_change(|_| {
        later(
            || command(&["close-all"]) && command(&["history-clear"]),
            |_| {},
        );
    });
    let weak = shell.weak();
    let last = Row::button(&t("Show the last one again", &[]), "");
    let last = last.on_change(move |_| {
        if let Some(shell) = weak.upgrade() {
            later(|| command(&["history-pop"]), move |_| shell.close());
        }
    });
    page.heading("");
    page.add(&clear);
    page.add(&last);
    shell.feed(
        |teller| {
            let bus = Bus::session().ok();
            let open = || Dunst::new(&Bus::session()?).watch();
            follow(&teller, EVERY, open, || read(bus.as_ref()));
        },
        move |news: News| {
            let notes = news.notes.as_deref().unwrap_or_default();
            let help = match (&news.notes, notes.len()) {
                (None, _) => t("Notifications aren't running", &[]),
                (Some(_), 0) => t("There are no notifications", &[]),
                (Some(_), _) => String::new(),
            };
            top::tell(&title, &help);
            disturb.set(match news.quiet {
                Some(true) => "yes",
                _ => "no",
            });
            disturb.set_sensitive(news.quiet.is_some());
            let all: Vec<Item> = notes.iter().take(MOST).map(item).collect();
            items.show(&all);
            clear.set_visible(!notes.is_empty());
            last.set_visible(!notes.is_empty());
        },
    );
}
