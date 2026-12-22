use std::rc::Rc;

use bar_forecast::{Day, Weather, day, on, round, word};
use solanum_common::look::{Page, Row};
use solanum_common::words::t;

use crate::shell::{SETTINGS, Shell};

fn now(page: &Page, weather: &Weather) {
    let units = weather.units;
    let parts = [
        t("Feels like %s°", &[&round(weather.feels)]),
        t("humidity %d%%", &[&weather.humidity]),
        t("wind %s %s", &[&round(weather.wind), &units.speed()]),
    ];
    let row = Row::note(&weather.summary, "").help(&parts.join(", "));
    page.add(&row);
}

fn ahead(page: &Page, each: &Day) {
    let sky = word(each.code);
    let wet = (51..=86).contains(&each.code);
    let sky = match each.rain {
        Some(rain) if rain > 0 && wet => format!("{sky}, {rain}%"),
        Some(rain) if rain > 0 => t("%s, rain %d%%", &[&sky, &rain]),
        _ => sky,
    };
    let warmth = format!("{}°\u{a0}\u{a0}{}°", round(each.high), round(each.low));
    page.add(&Row::note(&day(&each.date), &warmth).help(&sky));
}

pub fn build(shell: &Rc<Shell>) {
    let frame = shell.frame();
    let from = t("Weather from Open-Meteo", &[]);
    let page = frame.page("weather", &from, "");
    let weather = Weather::read();
    match &weather {
        Some(weather) => {
            now(&page, weather);
            for each in &weather.days {
                ahead(&page, each);
            }
        }
        None if on() => page.add(&Row::note(&t("No fresh weather yet", &[]), "")),
        None => page.add(&Row::note(&t("The weather is off", &[]), "")),
    }
    let weak = shell.weak();
    let label = match on() {
        true => "Place and units",
        false => "Turn it on in Settings",
    };
    let more = Row::button(&t(label, &[]), "");
    page.add(&more.on_change(move |_| {
        if let Some(shell) = weak.upgrade() {
            shell.leave(SETTINGS, &["open", "bar", "weather"]);
        }
    }));
}
