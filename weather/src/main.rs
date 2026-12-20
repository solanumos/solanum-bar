mod bar;
mod fetch;
mod place;

use std::env;
use std::process::ExitCode;

use bar_forecast::{Weather, clock, round, word};
use solanum_common::log;
use solanum_common::words::{self, t};

const USAGE: &str = "usage: solanum-weather [update | bar]

Prints the weather it has. update asks Open-Meteo for it again, with no account,
when weather=yes is in ~/.config/solanum/bar/weather.conf, and forgets it when it
isn't. It sends where you are, to about a kilometre: place= in
~/.config/solanum/desktop/place.conf, or your time zone's main city. bar prints it
for the bar.";

fn show() -> Result<(), String> {
    let weather = Weather::read().ok_or_else(|| match bar_forecast::on() {
        true => t("There's no weather from the last three hours", &[]),
        false => t("The weather is off: Settings turns it on", &[]),
    })?;
    let degrees = weather.units.degrees();
    let [now, feels] = [weather.temperature, weather.feels].map(round);
    println!(
        "{}",
        t(
            "%s%s, %s, feels like %s%s, at %s",
            &[
                &now,
                &degrees,
                &word(weather.code).to_lowercase(),
                &feels,
                &degrees,
                &clock(weather.fetched),
            ],
        )
    );
    Ok(())
}

fn update() -> Result<(), String> {
    if !bar_forecast::on() {
        let gone = Weather::forget();
        if gone.map_err(|error| t("The weather can't be forgotten: %s", &[&error]))? {
            bar::poke();
        }
        return Ok(());
    }
    let weather = fetch::weather(place::here()?, bar_forecast::units())?;
    weather
        .write()
        .map_err(|error| t("The weather can't be saved: %s", &[&error]))?;
    bar::poke();
    Ok(())
}

fn main() -> ExitCode {
    log::start("solanum-weather");
    words::start("bar");
    let args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args.as_slice() {
        [] => show(),
        ["update"] => update(),
        ["bar"] => {
            bar::show();
            Ok(())
        }
        ["-h" | "--help"] => {
            println!("{}", t(USAGE, &[]));
            Ok(())
        }
        _ => {
            eprintln!("{}", t(USAGE, &[]));
            return ExitCode::from(2);
        }
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("solanum-weather: {why}");
            ExitCode::FAILURE
        }
    }
}
