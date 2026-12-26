use std::fs;
use std::path::Path;

use solanum_common::config::Conf;
use solanum_common::words::t;

const ZONES: &str = "/usr/share/zoneinfo";
const LOCALTIME: &str = "/etc/localtime";
const TABLES: [&str; 2] = ["zone1970.tab", "zone.tab"];
const ZONE: &str = "zone";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub latitude: f64,
    pub longitude: f64,
}

fn decimal(text: &str, most: f64) -> Option<f64> {
    let bare = text.strip_prefix('-').unwrap_or(text);
    let plain = bare
        .bytes()
        .all(|byte| byte.is_ascii_digit() || byte == b'.');
    let value: f64 = text.parse().ok().filter(|_| plain && !bare.is_empty())?;
    (-most..=most).contains(&value).then_some(value)
}

fn degrees(text: &str, whole: usize) -> Option<f64> {
    let (sign, digits) = match text.strip_prefix('-') {
        Some(digits) => (-1.0, digits),
        None => (1.0, text.strip_prefix('+')?),
    };
    if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let part = |from: usize, to: usize| digits.get(from..to)?.parse::<f64>().ok();
    let seconds = match digits.len() - whole.min(digits.len()) {
        2 => 0.0,
        4 => part(whole + 2, whole + 4)?,
        _ => return None,
    };
    let minutes = part(whole, whole + 2)?;
    Some(sign * (part(0, whole)? + minutes / 60.0 + seconds / 3600.0))
}

fn listed(text: &str) -> Option<Place> {
    let middle = 1 + text.get(1..)?.find(['+', '-'])?;
    Some(Place {
        latitude: degrees(&text[..middle], 2)?,
        longitude: degrees(&text[middle..], 3)?,
    })
}

fn system_zone() -> Option<String> {
    let target = fs::canonicalize(LOCALTIME).ok()?;
    let target = target.to_str()?;
    Some(target.split_once("/zoneinfo/")?.1.to_string())
}

fn looked_up(zone: &str) -> Option<Place> {
    TABLES.iter().find_map(|table| {
        let text = fs::read_to_string(Path::new(ZONES).join(table)).ok()?;
        text.lines().find_map(|line| {
            let mut fields = line.split('\t').skip(1);
            let place = fields.next()?;
            (fields.next()? == zone).then(|| listed(place))?
        })
    })
}

fn of_zone() -> Result<Place, String> {
    let zone = system_zone().ok_or_else(|| t("The time zone can't be read", &[]))?;
    looked_up(&zone).ok_or_else(|| {
        t(
            "The time zone %s has no main city, so choose your location in Settings",
            &[&zone],
        )
    })
}

pub fn here() -> Result<Place, String> {
    let conf = Conf::load("desktop", "place.conf");
    let chosen = conf.text("place").unwrap_or(ZONE);
    if chosen == ZONE {
        return of_zone();
    }
    let place = chosen.split_once(',').and_then(|(latitude, longitude)| {
        Some(Place {
            latitude: decimal(latitude.trim(), 90.0)?,
            longitude: decimal(longitude.trim(), 180.0)?,
        })
    });
    place.ok_or_else(|| {
        t(
            "%s isn't a place: it's zone, or a latitude and a longitude such as 36.19,44.01",
            &[&chosen],
        )
    })
}
