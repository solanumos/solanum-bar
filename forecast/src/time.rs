use std::time::{SystemTime, UNIX_EPOCH};

use solanum_common::words::t;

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

pub fn clock(at: i64) -> String {
    let parts = local(at);
    format!("{:02}:{:02}", parts.tm_hour, parts.tm_min)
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
