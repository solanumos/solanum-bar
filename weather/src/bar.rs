use bar_forecast::{Weather, day, round, word};
use serde_json::json;
use solanum_common::words::t;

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
    println!(
        "{}",
        json!({"text": warmth, "alt": warmth, "tooltip": lines(&weather).join("\n")})
    );
}
