use std::rc::Rc;

use bar_forecast::{Day, Weather, day, here, on, round, word};
use solanum_common::look::gtk;
use solanum_common::look::gtk::prelude::*;
use solanum_common::look::{Page, Row};
use solanum_common::words::t;

use crate::find::classed;
use crate::shell::{SETTINGS, Shell};
use crate::top;

struct Columns([gtk::SizeGroup; 3]);

fn label(text: &str, class: &str) -> gtk::Label {
    let label = gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .wrap(true)
        .build();
    label.add_css_class(class);
    label
}

fn degrees(warmth: f64) -> String {
    let mark = match gtk::Widget::default_direction() {
        gtk::TextDirection::Rtl => "\u{200e}",
        _ => "",
    };
    format!("{mark}{}°", round(warmth))
}

fn now(shell: &Shell, weather: &Weather) -> gtk::Box {
    let units = weather.units;
    let parts = [
        t("Feels like %s°", &[&round(weather.feels)]),
        t("humidity %d%%", &[&weather.humidity]),
        t("wind %s %s", &[&round(weather.wind), &units.speed()]),
    ];
    let parts = parts.join(", ");
    let sky = word(weather.code);
    let warmth = degrees(weather.temperature);
    let said = [warmth.as_str(), &sky, &parts].join(". ");
    shell.window.set_title(Some(&said));
    let warmth = label(&warmth, "title");
    let words = gtk::Box::new(gtk::Orientation::Vertical, 0);
    words.set_hexpand(true);
    words.set_valign(gtk::Align::Center);
    words.append(&label(&sky, "sky"));
    words.append(&label(&parts, "help"));
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    line.add_css_class("now");
    line.append(&warmth);
    line.append(&words);
    line
}

fn sky(each: &Day) -> String {
    let sky = word(each.code);
    let wet = (51..=86).contains(&each.code);
    match each.rain {
        Some(rain) if rain > 0 && wet => format!("{sky}, {rain}%"),
        Some(rain) if rain > 0 => t("%s, rain %d%%", &[&sky, &rain]),
        _ => sky,
    }
}

impl Columns {
    fn new() -> Columns {
        Columns([(); 3].map(|()| gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal)))
    }

    fn row(&self, each: &Day) -> Row {
        let [high, low] = [each.high, each.low].map(degrees);
        let row = Row::note(&day(&each.date), &low).help(&sky(each));
        row.beside(&high);
        row.add_css_class("ahead");
        let help = classed::<gtk::Label>(&row, "help");
        let text = help.as_ref().and_then(|help| help.parent());
        let control = classed::<gtk::Box>(&row, "control");
        let (Some(help), Some(text), Some(control)) =
            (help, text.and_downcast::<gtk::Box>(), control)
        else {
            return row;
        };
        let figures = [control.first_child(), control.last_child()];
        let line = text.parent().and_downcast::<gtk::Box>();
        let ([Some(high), Some(low)], Some(line)) = (figures, line) else {
            return row;
        };
        if let Some(high) = high.downcast_ref::<gtk::Label>() {
            high.set_xalign(1.0);
        }
        high.add_css_class("high");
        control.set_spacing(0);
        text.set_hexpand(false);
        text.remove(&help);
        line.set_spacing(0);
        line.insert_child_after(&help, Some(&text));
        help.set_hexpand(true);
        for (group, part) in self.0.iter().zip([text.upcast(), high, low]) {
            group.add_widget(&part);
        }
        row
    }
}

fn show(page: &Page, weather: &Weather) {
    let columns = Columns::new();
    for each in &weather.days {
        page.add(&columns.row(each));
    }
}

pub fn build(shell: &Rc<Shell>) {
    let frame = shell.frame();
    let words = t("Weather", &[]);
    let weather = Weather::read();
    match &weather {
        Some(weather) => frame.top().append(&now(shell, weather)),
        None => {
            let why = match on().then(here) {
                None => t("The weather is off", &[]),
                Some(Err(why)) => why,
                Some(Ok(_)) => t("No fresh weather yet", &[]),
            };
            let title = top::title(&frame, &words);
            top::tell(&title, &why);
        }
    }
    let page = frame.page("weather", &words, "");
    if let Some(weather) = &weather {
        show(&page, weather);
    }
    let weak = shell.weak();
    let more = match on() {
        true => {
            page.heading("");
            let row = Row::button(&t("Settings", &[]), "");
            row.beside(&t("From Open-Meteo", &[]));
            row
        }
        false => Row::button(&t("Turn it on in Settings", &[]), ""),
    };
    page.add(&more.on_change(move |_| {
        if let Some(shell) = weak.upgrade() {
            shell.leave(SETTINGS, &["open", "bar", "weather"]);
        }
    }));
}
