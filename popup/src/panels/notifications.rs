use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, SystemTime};

use serde_json::Value;
use solanum_common::bus::Bus;
use solanum_common::bus::dunst::{Dunst, Note, Urgency};
use solanum_common::look::Row;
use solanum_common::look::gtk::pango;
use solanum_common::look::gtk::prelude::*;
use solanum_common::run::Limit;
use solanum_common::words::t;
use solanum_common::{fs, log, paths};

use crate::feed::{follow, later};
use crate::items::{Item, Items};
use crate::shell::{SETTINGS, Shell};
use crate::top;

const DUNSTCTL: &str = "dunstctl";
const QUIET: &str = "do-not-disturb";
const ASKING: u64 = 5;
const EVERY: Duration = Duration::from_secs(5);
const SERVICE: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
const COMMANDS: &str = "org.dunstproject.cmd0";
const UPTIME: &str = "/proc/uptime";
const READ: &str = "bar/read";
const APART: [&str; 4] = ["br", "p", "div", "li"];
const TAGS: [&str; 29] = [
    "a", "b", "i", "u", "s", "ul", "ol", "span", "img", "strong", "em", "tt", "code", "pre", "big",
    "small", "sub", "sup", "font", "h1", "h2", "h3", "h4", "h5", "h6", "br", "p", "div", "li",
];
const LONGEST: usize = 240;
const MOST: usize = 50;

struct News {
    at: Option<u64>,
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

fn now() -> Option<u64> {
    let text = std::fs::read_to_string(UPTIME).ok()?;
    let up: f64 = text.split_whitespace().next()?.parse().ok()?;
    Some((up * 1e6) as u64)
}

fn read(bus: Option<&Bus>) -> News {
    News {
        at: now(),
        quiet: quiet(),
        notes: bus.and_then(|bus| Dunst::new(bus).history().ok()),
    }
}

fn tag(text: &str) -> Option<(String, &str)> {
    let (tag, left) = text.split_once('>')?;
    let name = tag.trim_start_matches('/').split([' ', '/']).next()?;
    let name = name.to_ascii_lowercase();
    TAGS.contains(&name.as_str()).then_some((name, left))
}

fn known(text: &str) -> bool {
    let word = text.split_once(';').map_or("", |(word, _)| word);
    let number = word.strip_prefix('#').unwrap_or_default();
    let number = number.strip_prefix('x').unwrap_or(number);
    let digits = number.chars().all(|digit| digit.is_ascii_hexdigit());
    ["amp", "lt", "gt", "quot", "apos"].contains(&word) || (digits && !number.is_empty())
}

fn bare(text: &str) -> String {
    let (mut bare, mut rest) = (String::new(), text);
    while let Some(at) = rest.find(['<', '&']) {
        let (before, sign) = rest.split_at(at);
        bare.push_str(before);
        let after = &sign[1..];
        rest = match (sign.starts_with('<'), tag(after)) {
            (true, Some((name, left))) => {
                let parts = APART.contains(&name.as_str());
                if parts && !bare.is_empty() && !bare.ends_with('\n') {
                    bare.push('\n');
                }
                left
            }
            (true, None) => {
                bare.push_str("&lt;");
                after
            }
            (false, _) => {
                bare.push_str(if known(after) { "&" } else { "&amp;" });
                after
            }
        };
    }
    bare + rest
}

fn plain(text: &str) -> String {
    let bare = bare(text);
    let parsed = pango::parse_markup(&bare, '\0');
    let text = parsed.map_or(bare, |(_, text, _)| text.to_string());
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
        1440..2880 => t("1 day ago", &[]),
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

fn mark(at: u64) {
    let path = paths::runtime().join(READ);
    let folder = path.parent().map_or(Ok(()), std::fs::create_dir_all);
    let kept = folder.and_then(|()| fs::write(&path, format!("{at}\n").as_bytes()));
    if let Err(error) = kept {
        log::warn(format_args!("the bar still calls them unread: {error}"));
    }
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
    let items = Items::new(&frame, &page, &disturb, |id, _| dismiss(id)).wide();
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
    shell.more(&page, "notifications", SETTINGS);
    let seen = Rc::new(Cell::new(None));
    let read_until = seen.clone();
    shell.at_the_end(move || {
        if let Some(at) = read_until.get() {
            mark(at);
        }
    });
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
            if !notes.is_empty() {
                seen.set(news.at);
            }
        },
    );
}
