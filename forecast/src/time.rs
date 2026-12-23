use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use solanum_common::words::t;
use solanum_common::{fs, paths};

const SIDE: &str = "vertical.jsonc";
const HALF: &str = "%I";
const MOST: u64 = 64 << 10;
const WEEK: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

pub fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| {
        i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
    })
}

fn local(at: i64) -> libc::tm {
    let time: libc::time_t = at;
    let mut parts: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&time, &mut parts) };
    parts
}

fn split(date: &str) -> Option<[i32; 3]> {
    let mut parts = date.split('-').map(|part| {
        let digits = part.bytes().all(|byte| byte.is_ascii_digit());
        digits.then(|| part.parse::<i32>().ok())?
    });
    let (year, month, day) = (parts.next()??, parts.next()??, parts.next()??);
    let sound = (1970..=9999).contains(&year) && (1..=12).contains(&month);
    let sound = sound && (1..=31).contains(&day) && parts.next().is_none();
    sound.then_some([year, month, day])
}

pub fn date(date: &str) -> bool {
    split(date).is_some()
}

pub fn half() -> bool {
    let bar = paths::yours("bar");
    let config = bar.join("config.jsonc");
    let read = |path: &Path| fs::read_text(path, MOST).unwrap_or_default();
    let target = std::fs::read_link(&config).unwrap_or_default();
    let own = read(&config);
    let file = match target.ends_with(SIDE) || own.contains(SIDE) {
        true => "side/clock.jsonc",
        false => "options/clock.jsonc",
    };
    own.contains(HALF) || read(&bar.join(file)).contains(HALF)
}

pub fn told(hour: i32, minute: i32, half: bool) -> String {
    if !half {
        return format!("{hour:02}:{minute:02}");
    }
    let shown = (hour + 11) % 12 + 1;
    let part = if hour < 12 { "AM" } else { "PM" };
    format!("{shown}:{minute:02} {}", t(part, &[]))
}

pub fn clock(at: i64) -> String {
    let parts = local(at);
    told(parts.tm_hour, parts.tm_min, half())
}

pub fn day(date: &str) -> String {
    let Some([year, month, day]) = split(date) else {
        return date.to_string();
    };
    let today = local(now());
    if [today.tm_year + 1900, today.tm_mon + 1, today.tm_mday] == [year, month, day] {
        return t("Today", &[]);
    }
    let mut parts: libc::tm = unsafe { std::mem::zeroed() };
    parts.tm_year = year - 1900;
    parts.tm_mon = month - 1;
    parts.tm_mday = day;
    parts.tm_hour = 12;
    parts.tm_isdst = -1;
    unsafe { libc::mktime(&mut parts) };
    let at = usize::try_from(parts.tm_wday).unwrap_or(0);
    t(WEEK[at % WEEK.len()], &[])
}
