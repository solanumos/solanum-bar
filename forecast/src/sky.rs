use solanum_common::words::t;

pub fn word(code: u16) -> String {
    let word = match code {
        0 => "Clear",
        1 => "Mostly clear",
        2 => "Partly cloudy",
        3 => "Cloudy",
        4..=48 => "Fog",
        49..=57 => "Drizzle",
        58..=67 => "Rain",
        68..=77 => "Snow",
        78..=82 => "Showers",
        83..=86 => "Snow showers",
        _ => "Thunderstorms",
    };
    t(word, &[])
}
