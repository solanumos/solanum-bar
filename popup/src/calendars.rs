use solanum_common::words::t;

const ISLAMIC: i64 = 227_015;
const PERSIAN: i64 = 226_896;
const HEBREW: i64 = -1_373_427;

const ISLAMIC_MONTHS: [&str; 12] = [
    "Muharram",
    "Safar",
    "Rabi' al-Awwal",
    "Rabi' al-Thani",
    "Jumada al-Ula",
    "Jumada al-Akhirah",
    "Rajab",
    "Sha'ban",
    "Ramadan",
    "Shawwal",
    "Dhu al-Qa'dah",
    "Dhu al-Hijjah",
];
const PERSIAN_MONTHS: [&str; 12] = [
    "Farvardin",
    "Ordibehesht",
    "Khordad",
    "Tir",
    "Mordad",
    "Shahrivar",
    "Mehr",
    "Aban",
    "Azar",
    "Dey",
    "Bahman",
    "Esfand",
];
const HEBREW_MONTHS: [&str; 13] = [
    "Nisan", "Iyyar", "Sivan", "Tammuz", "Av", "Elul", "Tishri", "Heshvan", "Kislev", "Tevet",
    "Shevat", "Adar", "Adar II",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Other {
    Islamic,
    Persian,
    Hebrew,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Date {
    pub year: i64,
    pub month: i64,
    pub day: i64,
}

fn fixed(date: Date) -> i64 {
    let Date { year, month, day } = date;
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let shift = match (month, leap) {
        (..=2, _) => 0,
        (_, true) => -1,
        (_, false) => -2,
    };
    let before = year - 1;
    365 * before + before.div_euclid(4) - before.div_euclid(100)
        + before.div_euclid(400)
        + (367 * month - 362).div_euclid(12)
        + shift
        + day
}

fn from_islamic(year: i64, month: i64, day: i64) -> i64 {
    day + 29 * (month - 1)
        + (6 * month - 1).div_euclid(11)
        + (year - 1) * 354
        + (3 + 11 * year).div_euclid(30)
        + ISLAMIC
        - 1
}

fn islamic(day: i64) -> Date {
    let year = (30 * (day - ISLAMIC) + 10646).div_euclid(10631);
    let month = (11 * (day - from_islamic(year, 1, 1)) + 330).div_euclid(325);
    Date {
        year,
        month,
        day: day - from_islamic(year, month, 1) + 1,
    }
}

fn from_persian(year: i64, month: i64, day: i64) -> i64 {
    let shifted = year - if year > 0 { 474 } else { 473 };
    let cycle = shifted.rem_euclid(2820) + 474;
    let months = match month {
        ..=7 => 31 * (month - 1),
        _ => 30 * (month - 1) + 6,
    };
    PERSIAN - 1
        + 1_029_983 * shifted.div_euclid(2820)
        + 365 * (cycle - 1)
        + (682 * cycle - 110).div_euclid(2816)
        + months
        + day
}

fn persian(day: i64) -> Date {
    let since = day - from_persian(475, 1, 1);
    let within = since.rem_euclid(1_029_983);
    let years = match within {
        1_029_982 => 2820,
        _ => (2816 * within + 1_031_337).div_euclid(1_028_522),
    };
    let counted = 474 + 2820 * since.div_euclid(1_029_983) + years;
    let year = if counted > 0 { counted } else { counted - 1 };
    let in_year = 1 + day - from_persian(year, 1, 1);
    let month = match in_year {
        ..=186 => (in_year + 30).div_euclid(31),
        _ => (in_year - 6 + 29).div_euclid(30),
    };
    Date {
        year,
        month,
        day: day - from_persian(year, month, 1) + 1,
    }
}

fn hebrew_leap(year: i64) -> bool {
    (7 * year + 1).rem_euclid(19) < 7
}

fn hebrew_elapsed(year: i64) -> i64 {
    let months = (235 * year - 234).div_euclid(19);
    let days = 29 * months + (12084 + 13753 * months).div_euclid(25920);
    days + i64::from((3 * (days + 1)).rem_euclid(7) < 3)
}

fn hebrew_new_year(year: i64) -> i64 {
    let [before, now, after] = [year - 1, year, year + 1].map(hebrew_elapsed);
    let late = match (after - now, now - before) {
        (356, _) => 2,
        (_, 382) => 1,
        _ => 0,
    };
    HEBREW + now + late
}

fn hebrew_days(year: i64, month: i64) -> i64 {
    let length = hebrew_new_year(year + 1) - hebrew_new_year(year);
    let short = match month {
        2 | 4 | 6 | 10 | 13 => true,
        12 => !hebrew_leap(year),
        8 => length % 10 != 5,
        9 => length % 10 == 3,
        _ => false,
    };
    if short { 29 } else { 30 }
}

fn from_hebrew(year: i64, month: i64, day: i64) -> i64 {
    let last = if hebrew_leap(year) { 13 } else { 12 };
    let past = match month {
        ..=6 => (7..=last).chain(1..month).collect::<Vec<i64>>(),
        _ => (7..month).collect(),
    };
    let past = past.into_iter().map(|month| hebrew_days(year, month));
    hebrew_new_year(year) + past.sum::<i64>() + day - 1
}

fn hebrew(day: i64) -> Date {
    let mut year = ((day - HEBREW) * 98496).div_euclid(35_975_351);
    while hebrew_new_year(year + 1) <= day {
        year += 1;
    }
    let mut month = if day < from_hebrew(year, 1, 1) { 7 } else { 1 };
    while day > from_hebrew(year, month, hebrew_days(year, month)) {
        month += 1;
    }
    Date {
        year,
        month,
        day: day - from_hebrew(year, month, 1) + 1,
    }
}

impl Other {
    pub fn named(word: &str) -> Option<Other> {
        match word {
            "islamic" => Some(Other::Islamic),
            "persian" => Some(Other::Persian),
            "hebrew" => Some(Other::Hebrew),
            _ => None,
        }
    }

    pub fn date(self, date: Date) -> Date {
        let day = fixed(date);
        match self {
            Other::Islamic => islamic(day),
            Other::Persian => persian(day),
            Other::Hebrew => hebrew(day),
        }
    }

    fn month(self, date: Date) -> String {
        let at = usize::try_from(date.month - 1).unwrap_or(0);
        let name = match self {
            Other::Islamic => ISLAMIC_MONTHS.get(at),
            Other::Persian => PERSIAN_MONTHS.get(at),
            Other::Hebrew if at == 11 && hebrew_leap(date.year) => Some(&"Adar I"),
            Other::Hebrew => HEBREW_MONTHS.get(at),
        };
        name.map_or(String::new(), |name| t(name, &[]))
    }

    pub fn months(self, first: Date, last: Date) -> String {
        let (first, last) = (self.date(first), self.date(last));
        let (from, to) = (self.month(first), self.month(last));
        if first.year != last.year {
            return format!("{from} {} – {to} {}", first.year, last.year);
        }
        if first.month != last.month {
            return format!("{from} – {to} {}", last.year);
        }
        format!("{to} {}", last.year)
    }
}
