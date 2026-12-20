use std::time::Duration;

use bar_forecast::{Day, Units, Weather, now, summary};
use serde::Deserialize;
use solanum_common::words::t;
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use crate::place::Place;

const API: &str = "https://api.open-meteo.com/v1/forecast";
const NOW: &str =
    "temperature_2m,apparent_temperature,relative_humidity_2m,wind_speed_10m,weather_code";
const DAILY: &str =
    "weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max";
const DAYS: usize = 5;
const LIMIT: Duration = Duration::from_secs(20);
const MOST: u64 = 64 * 1024;

#[derive(Deserialize)]
struct Current {
    temperature_2m: f64,
    apparent_temperature: f64,
    relative_humidity_2m: f64,
    wind_speed_10m: f64,
    weather_code: u16,
}

#[derive(Deserialize)]
struct Daily {
    time: Vec<String>,
    weather_code: Vec<u16>,
    temperature_2m_max: Vec<f64>,
    temperature_2m_min: Vec<f64>,
    precipitation_probability_max: Vec<Option<f64>>,
}

#[derive(Deserialize)]
struct Answer {
    current: Current,
    daily: Daily,
}

fn url(place: Place, units: Units) -> String {
    let (latitude, longitude) = (place.latitude, place.longitude);
    let wind = match units {
        Units::Celsius => "kmh",
        Units::Fahrenheit => "mph",
    };
    let units = units.word();
    format!(
        "{API}?latitude={latitude:.2}&longitude={longitude:.2}&current={NOW}&daily={DAILY}&timezone=auto&forecast_days={DAYS}&temperature_unit={units}&wind_speed_unit={wind}"
    )
}

fn got(url: &str) -> Result<String, ureq::Error> {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    let agent: Agent = Agent::config_builder()
        .tls_config(tls)
        .https_only(true)
        .max_redirects(0)
        .timeout_global(Some(LIMIT))
        .user_agent("solanum-weather")
        .build()
        .into();
    let mut answer = agent.get(url).call()?;
    answer.body_mut().with_config().limit(MOST).read_to_string()
}

fn percent(value: f64) -> Option<u8> {
    (0.0..=100.0).contains(&value).then(|| value.round() as u8)
}

impl Daily {
    fn days(&self) -> Option<Vec<Day>> {
        let day = |(at, date): (usize, &String)| {
            let rain = self.precipitation_probability_max.get(at).copied();
            Some(Day {
                date: date.clone(),
                code: *self.weather_code.get(at)?,
                high: *self.temperature_2m_max.get(at)?,
                low: *self.temperature_2m_min.get(at)?,
                rain: rain.flatten().and_then(percent),
            })
        };
        self.time.iter().take(DAYS).enumerate().map(day).collect()
    }
}

fn read(text: &str, units: Units) -> Option<Weather> {
    let answer: Answer = serde_json::from_str(text).ok()?;
    let current = &answer.current;
    let weather = Weather {
        fetched: now(),
        summary: summary(current.temperature_2m, units, current.weather_code),
        units,
        temperature: answer.current.temperature_2m,
        feels: answer.current.apparent_temperature,
        humidity: percent(answer.current.relative_humidity_2m)?,
        wind: answer.current.wind_speed_10m,
        code: answer.current.weather_code,
        days: answer.daily.days()?,
    };
    weather.sound().then_some(weather)
}

pub fn weather(place: Place, units: Units) -> Result<Weather, String> {
    let text =
        got(&url(place, units)).map_err(|error| t("Open-Meteo didn't answer: %s", &[&error]))?;
    read(&text, units).ok_or_else(|| t("Open-Meteo's answer isn't a forecast", &[]))
}
