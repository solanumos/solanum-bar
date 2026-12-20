use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use bar_forecast::{Weather, day, round, word};
use serde_json::json;
use solanum_common::words::t;

const WAYBAR: &str = "waybar";
const SIGNAL: libc::c_int = 10;

fn lines(weather: &Weather) -> Vec<String> {
    let (degrees, speed) = (weather.units.degrees(), weather.units.speed());
    let feels = round(weather.feels);
    let sky = word(weather.code);
    let mut lines = vec![
        t("%s, feels like %s%s", &[&sky, &feels, &degrees]),
        t(
            "Humidity %d%%, wind %s %s",
            &[&weather.humidity, &round(weather.wind), &speed],
        ),
    ];
    for one in &weather.days {
        let (high, low) = (round(one.high), round(one.low));
        let shown = format!("{}  {high}° {low}°  {}", day(&one.date), word(one.code));
        lines.push(match one.rain {
            Some(rain) => t("%s, rain %d%%", &[&shown, &rain]),
            None => shown,
        });
    }
    lines
}

pub fn show() {
    let Some(weather) = Weather::read().filter(|_| bar_forecast::on()) else {
        return;
    };
    let warmth = format!("{}°", round(weather.temperature));
    let text = format!("{warmth} {}", word(weather.code).to_uppercase());
    println!(
        "{}",
        json!({"text": text, "alt": warmth, "tooltip": lines(&weather).join("\n")})
    );
}

fn takes(process: &Path, signal: libc::c_int) -> bool {
    let status = fs::read_to_string(process.join("status")).unwrap_or_default();
    let bit = 1u64 << (signal - 1);
    status.lines().any(|line| {
        let mask = line
            .strip_prefix("SigBlk:")
            .or_else(|| line.strip_prefix("SigCgt:"));
        mask.and_then(|mask| u64::from_str_radix(mask.trim(), 16).ok())
            .is_some_and(|mask| mask & bit != 0)
    })
}

pub fn poke() {
    let owner = unsafe { libc::geteuid() };
    let signal = libc::SIGRTMIN() + SIGNAL;
    for entry in fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Ok(pid) = entry.file_name().to_string_lossy().parse::<libc::pid_t>() else {
            continue;
        };
        let ours = fs::metadata(entry.path()).is_ok_and(|info| info.uid() == owner);
        let name = fs::read_to_string(entry.path().join("comm")).unwrap_or_default();
        if ours && name.trim_end() == WAYBAR && takes(&entry.path(), signal) {
            unsafe { libc::kill(pid, signal) };
        }
    }
}
