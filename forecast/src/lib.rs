mod place;
mod sky;
mod time;

use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use solanum_common::config::Conf;
use solanum_common::words::t;
use solanum_common::{fs, log, paths};

pub use place::{Place, here};
pub use sky::word;
pub use time::{clock, day, half, now, told};

const MOST: u64 = 64 * 1024;
const FRESH: i64 = 3 * 60 * 60;
const AHEAD: i64 = 5 * 60;
const DAYS: usize = 7;
const LINE: usize = 60;

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Units {
    #[default]
    Celsius,
    Fahrenheit,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Day {
    pub date: String,
    pub code: u16,
    pub high: f64,
    pub low: f64,
    pub rain: Option<u8>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Weather {
    pub fetched: i64,
    pub summary: String,
    pub units: Units,
    pub temperature: f64,
    pub feels: f64,
    pub humidity: u8,
    pub wind: f64,
    pub code: u16,
    pub days: Vec<Day>,
}

impl Units {
    pub fn word(self) -> &'static str {
        match self {
            Units::Celsius => "celsius",
            Units::Fahrenheit => "fahrenheit",
        }
    }

    pub fn degrees(self) -> &'static str {
        match self {
            Units::Celsius => "°C",
            Units::Fahrenheit => "°F",
        }
    }

    pub fn speed(self) -> &'static str {
        match self {
            Units::Celsius => "km/h",
            Units::Fahrenheit => "mph",
        }
    }
}

pub fn on() -> bool {
    Conf::load("bar", "weather.conf").yes("weather") == Some(true)
}

pub fn units() -> Units {
    let chosen = Conf::load("bar", "weather.conf").word("units", &["celsius", "fahrenheit"]);
    match chosen.as_deref() {
        Some("fahrenheit") => Units::Fahrenheit,
        _ => Units::Celsius,
    }
}

pub fn file() -> PathBuf {
    paths::cache().join("weather.json")
}

fn warmth(value: f64) -> bool {
    (-150.0..=200.0).contains(&value)
}

impl Weather {
    pub fn sound(&self) -> bool {
        let day = |day: &Day| {
            warmth(day.high) && warmth(day.low) && time::date(&day.date) && day.rain <= Some(100)
        };
        warmth(self.temperature)
            && warmth(self.feels)
            && self.summary.chars().count() <= LINE
            && !self.summary.contains(char::is_control)
            && (0.0..=1000.0).contains(&self.wind)
            && self.humidity <= 100
            && self.days.len() <= DAYS
            && self.days.iter().all(day)
    }

    pub fn fresh(&self) -> bool {
        (-AHEAD..FRESH).contains(&(now() - self.fetched))
    }

    pub fn read() -> Option<Weather> {
        let text = match fs::read_text(&file(), MOST) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return None,
            Err(error) => {
                log::warn(format_args!("{} can't be read: {error}", file().display()));
                return None;
            }
        };
        let weather: Option<Weather> = serde_json::from_str(&text).ok();
        weather.filter(|weather| weather.sound() && weather.fresh())
    }

    pub fn write(&self) -> io::Result<()> {
        let text = serde_json::to_string(self)?;
        std::fs::create_dir_all(paths::cache())?;
        fs::install(&file(), text.as_bytes(), 0o600)
    }

    pub fn forget() -> io::Result<()> {
        match std::fs::remove_file(file()) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            done => done,
        }
    }
}

pub fn summary(temperature: f64, units: Units, code: u16) -> String {
    let (degrees, sky) = (units.degrees(), word(code).to_lowercase());
    t("%s%s, %s", &[&round(temperature), &degrees, &sky])
}

pub fn round(value: f64) -> String {
    (value.round() as i64).to_string()
}
