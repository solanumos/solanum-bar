use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use solanum_common::bus::Bus;
use solanum_common::bus::mpris::{Control, Mpris, Playback, Player};
use solanum_common::log;
use solanum_common::look::gtk::prelude::*;
use solanum_common::look::gtk::{self, gdk, gdk_pixbuf, gio, glib};
use solanum_common::look::{Frame, Page, Row};
use solanum_common::words::t;

use crate::feed::{follow, later};
use crate::find::classed;
use crate::items::press;
use crate::shell::Shell;
use crate::top;

const TICK: Duration = Duration::from_secs(1);
const COVER: i32 = 64;
const SHARP: i32 = 4;
const MOST: usize = 3;

struct Card {
    about: Row,
    control: Row,
    shown: Player,
}

struct Media {
    frame: Frame,
    title: Row,
    page: Page,
    cards: RefCell<Vec<Card>>,
    asked: Cell<bool>,
}

fn act(player: &Player, control: Control) {
    let player = player.clone();
    later(
        move || Mpris::new(&Bus::session()?).control(&player, control),
        |done| {
            if let Err(error) = done {
                log::warn(format_args!("the player didn't answer: {error}"));
            }
        },
    );
}

fn minutes(time: Duration) -> String {
    let seconds = time.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match hours {
        0 => format!("{minutes}:{seconds:02}"),
        _ => format!("{hours}:{minutes:02}:{seconds:02}"),
    }
}

fn progress(player: &Player) -> String {
    let state = match player.playback {
        Playback::Playing => t("Playing", &[]),
        Playback::Paused => t("Paused", &[]),
        Playback::Stopped => t("Stopped", &[]),
    };
    match (player.position, player.length) {
        (Some(at), Some(length)) => {
            let times = [minutes(at.min(length)), minutes(length)];
            t("%s, %s of %s", &[&state, &times[0], &times[1]])
        }
        _ => state,
    }
}

fn pause_word(player: &Player) -> String {
    match player.playback {
        Playback::Playing => t("Pause", &[]),
        _ => t("Play", &[]),
    }
}

fn same(one: &Player, other: &Player) -> bool {
    let track = |player: &Player| {
        let player = player.clone();
        (
            player.service,
            player.title,
            player.artists,
            player.album,
            player.art,
        )
    };
    track(one) == track(other)
        && one.can_next == other.can_next
        && one.can_previous == other.can_previous
}

fn small(path: &Path) -> Result<gdk::Texture, glib::Error> {
    let side = COVER * SHARP;
    let size = gdk_pixbuf::Pixbuf::file_info(path);
    if size.is_none_or(|(_, wide, high)| wide.max(high) <= side) {
        return gdk::Texture::from_filename(path);
    }
    let picture = gdk_pixbuf::Pixbuf::from_file_at_scale(path, side, side, true)?;
    Ok(gdk::Texture::for_pixbuf(&picture))
}

fn cover(player: &Player) -> Option<gtk::Overlay> {
    let file = gio::File::for_uri(&player.art);
    let path = file.path().filter(|_| file.is_native())?;
    let picture = gtk::Picture::builder()
        .content_fit(gtk::ContentFit::Cover)
        .build();
    let room = gtk::Overlay::builder()
        .width_request(COVER)
        .height_request(COVER)
        .valign(gtk::Align::Start)
        .build();
    room.add_css_class("cover");
    room.add_overlay(&picture);
    let shown = picture.clone();
    later(
        move || small(&path),
        move |texture| match texture {
            Ok(texture) => shown.set_paintable(Some(&texture)),
            Err(error) => log::warn(format_args!("the cover can't be shown: {error}")),
        },
    );
    Some(room)
}

fn about(player: &Player) -> Row {
    let title = match player.title.as_str() {
        "" => t("Nothing is playing", &[]),
        title => title.to_string(),
    };
    let artists = player.artists.join(", ");
    let parts = [artists.as_str(), player.album.as_str()];
    let parts: Vec<&str> = parts.into_iter().filter(|part| !part.is_empty()).collect();
    let row = Row::note(&title, "").help(&parts.join(", "));
    top::dress(&row);
    if let (Some(words), Some(cover)) = (row.child(), cover(player)) {
        row.set_child(gtk::Widget::NONE);
        words.set_hexpand(true);
        words.set_valign(gtk::Align::Center);
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 16);
        line.append(&cover);
        line.append(&words);
        row.set_child(Some(&line));
        row.add_css_class("pictured");
    }
    row
}

fn step(row: &Row, player: &Player, control: Control, word: &str, first: bool) {
    let can = match control {
        Control::Next => player.can_next,
        _ => player.can_previous,
    };
    let button = gtk::Button::builder()
        .label(word)
        .focusable(false)
        .sensitive(can)
        .build();
    let player = player.clone();
    press(row, &button, move || act(&player, control));
    if let Some(box_) = classed::<gtk::Box>(row, "control") {
        match first {
            true => box_.prepend(&button),
            false => box_.append(&button),
        }
    }
}

impl Media {
    fn controls(&self, player: &Player) -> Row {
        let pressed = player.clone();
        let row = Row::button(&player.name, &pause_word(player))
            .help(&progress(player))
            .on_change(move |_| act(&pressed, Control::PlayPause));
        let (back, next) = (t("Back", &[]), t("Next", &[]));
        step(&row, player, Control::Previous, &back, true);
        step(&row, player, Control::Next, &next, false);
        let space = t("play or pause", &[]);
        let across = match (player.can_previous, player.can_next) {
            (true, true) => Some(("Left Right", t("back, next", &[]))),
            (true, false) => Some(("Left", t("back", &[]))),
            (false, true) => Some(("Right", t("next", &[]))),
            (false, false) => None,
        };
        let keys = gtk::EventControllerKey::new();
        let player = player.clone();
        keys.connect_key_pressed(move |_, key, _, _| {
            let control = match key {
                gdk::Key::Left | gdk::Key::KP_Left if player.can_previous => Control::Previous,
                gdk::Key::Right | gdk::Key::KP_Right if player.can_next => Control::Next,
                gdk::Key::space => Control::PlayPause,
                _ => return glib::Propagation::Proceed,
            };
            act(&player, control);
            glib::Propagation::Stop
        });
        row.add_controller(keys);
        let across = across.iter().map(|(keys, does)| (*keys, does.as_str()));
        let pairs: Vec<(&str, &str)> = [("Space", space.as_str())]
            .into_iter()
            .chain(across)
            .collect();
        self.frame.hints(&row, &pairs);
        row
    }

    fn show(&self, players: &[Player]) {
        let players = &players[..players.len().min(MOST)];
        self.title.set_visible(players.is_empty());
        let kept = {
            let cards = self.cards.borrow();
            let pairs = cards.iter().zip(players);
            cards.len() == players.len() && pairs.clone().all(|(card, new)| same(&card.shown, new))
        };
        if kept {
            for (card, new) in self.cards.borrow_mut().iter_mut().zip(players) {
                card.control.set(&pause_word(new));
                card.control.clone().help(&progress(new));
                card.shown = new.clone();
            }
            return;
        }
        let old = self.cards.take();
        let focused = old.iter().find(|card| card.control.has_focus());
        let focused = focused.map(|card| card.shown.service.clone());
        let mut cards = Vec::new();
        for (at, player) in players.iter().enumerate() {
            let card = Card {
                about: about(player),
                control: self.controls(player),
                shown: player.clone(),
            };
            match self.title.page() {
                Some(page) if at == 0 => page.add(&card.about),
                _ => self.page.add(&card.about),
            }
            self.page.add(&card.control);
            cards.push(card);
        }
        top::name(cards.first().map_or(&self.title, |card| &card.about));
        let new = !cards.is_empty() && !self.asked.replace(true);
        let same = |card: &&Card| Some(&card.shown.service) == focused.as_ref();
        let card = cards.iter().find(same).or(cards.first());
        if let Some(card) = card.filter(|_| new || focused.is_some()) {
            card.control.grab_focus();
        }
        for card in old {
            for row in [&card.about, &card.control] {
                if let Some(page) = row.page() {
                    page.remove(row);
                }
            }
        }
        self.cards.replace(cards);
    }
}

pub fn build(shell: &Rc<Shell>) {
    let frame = shell.frame();
    let help = "Music and videos show here while they play";
    let title = top::title(&frame, &t("Nothing is playing", &[]));
    top::tell(&title, &t(help, &[]));
    let page = frame.page("media", &t("Playing", &[]), "");
    let media = Media {
        frame,
        title,
        page,
        cards: RefCell::default(),
        asked: Cell::new(false),
    };
    shell.feed(
        |teller| {
            let bus = Bus::session();
            let read = || {
                let bus = bus.as_ref().ok()?;
                Mpris::new(bus).players().ok()
            };
            let open = || Mpris::new(&Bus::session()?).watch();
            follow(&teller, TICK, open, || read().unwrap_or_default());
        },
        move |players: Vec<Player>| media.show(&players),
    );
}
