use std::fs;
use std::io;
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;

use solanum_common::log;

use crate::files;
use crate::widget::{News, Widget};

const TIMES: &str = "/proc/stat";
const MEMORY: &str = "/proc/meminfo";
const HEAT: &str = "/sys/class/thermal/thermal_zone0/temp";
const EVERY: Duration = Duration::from_secs(30);

type Spent = (u64, u64);

struct Gauge {
    widget: Widget,
    file: &'static str,
    from: u64,
    until: u64,
    high: Option<u64>,
}

struct Load {
    spent: Option<Spent>,
    used: Option<u64>,
    warm: Option<u64>,
    gauges: [Gauge; 3],
}

fn spent() -> Option<Spent> {
    let text = fs::read_to_string(TIMES).ok()?;
    let times = text.lines().next()?.split_whitespace().skip(1).take(8);
    let times: Vec<u64> = times.map_while(|time| time.parse().ok()).collect();
    let idle: u64 = times.get(3..5)?.iter().sum();
    let all: u64 = times.iter().sum();
    Some((all - idle, all))
}

fn used() -> Option<u64> {
    let text = fs::read_to_string(MEMORY).ok()?;
    let size = |name: &str| -> Option<u64> {
        let line = text.lines().find_map(|line| line.strip_prefix(name))?;
        line.split_whitespace().next()?.parse().ok()
    };
    let (all, free) = (size("MemTotal:")?, size("MemAvailable:")?);
    (100 * all.saturating_sub(free)).checked_div(all)
}

fn warm() -> Option<u64> {
    let text = fs::read_to_string(HEAT).ok()?;
    Some(text.trim().parse::<u64>().ok()? / 1000)
}

fn between(before: &mut Option<u64>, now: Option<u64>) -> Option<u64> {
    let before = std::mem::replace(before, now).or(now)?;
    Some((before + now?) / 2)
}

impl Gauge {
    fn new(widget: Widget, file: &'static str, from: u64, until: u64) -> Gauge {
        Gauge {
            widget,
            file,
            from,
            until,
            high: None,
        }
    }

    fn tell(&self, high: Option<u64>) -> io::Result<()> {
        let path = files::own().join(self.file);
        match high {
            Some(high) => solanum_common::fs::write(&path, format!("{high}\n").as_bytes()),
            None => match fs::remove_file(path) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            },
        }
    }

    fn take(&mut self, average: Option<u64>) -> bool {
        let from = self.high.map_or(self.from, |_| self.until);
        let high = average.filter(|average| *average >= from);
        if high == self.high {
            return false;
        }
        if let Err(error) = self.tell(high) {
            log::warn(format_args!(
                "the bar isn't told of the {}: {error}",
                self.file
            ));
            return false;
        }
        self.high = high;
        true
    }
}

impl Load {
    fn new() -> Load {
        let gauges = [
            Gauge::new(Widget::Processor, "processor", 80, 70),
            Gauge::new(Widget::Memory, "memory", 85, 80),
            Gauge::new(Widget::Heat, "heat", 90, 80),
        ];
        for gauge in &gauges {
            let _ = gauge.tell(None);
        }
        Load {
            spent: spent(),
            used: None,
            warm: None,
            gauges,
        }
    }

    fn busy(&mut self) -> Option<u64> {
        let (before, now) = (std::mem::replace(&mut self.spent, spent())?, self.spent?);
        let (busy, all) = (
            now.0.saturating_sub(before.0),
            now.1.saturating_sub(before.1),
        );
        (100 * busy).checked_div(all)
    }

    fn look(&mut self) -> Vec<Widget> {
        let averages = [
            self.busy(),
            between(&mut self.used, used()),
            between(&mut self.warm, warm()),
        ];
        let gauges = self.gauges.iter_mut().zip(averages);
        let changed = gauges.filter_map(|(gauge, now)| gauge.take(now).then_some(gauge.widget));
        changed.collect()
    }
}

pub fn follow(sender: Sender<News>) -> io::Result<()> {
    let mut load = Load::new();
    let work = move || loop {
        thread::sleep(EVERY);
        for widget in load.look() {
            if sender.send(News::Changed(widget)).is_err() {
                return;
            }
        }
    };
    let named = thread::Builder::new().name(String::from("load"));
    named.spawn(work).map(drop)
}
