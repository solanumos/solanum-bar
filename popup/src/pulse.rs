use std::io::{self, BufRead, BufReader};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use serde_json::Value;
use solanum_common::run::Limit;
use solanum_common::words::t;

use crate::feed::Teller;

pub const PROGRAM: &str = "pactl";
const CLIENT: &str = " on client ";
const ASKING: u64 = 5;
const MOST: usize = 8 << 20;
const SETTLE: Duration = Duration::from_millis(60);
const EVERY: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Out,
    In,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Device {
    pub name: String,
    pub label: String,
    pub port: String,
    pub index: u64,
    pub sides: Vec<u32>,
    pub muted: bool,
    pub used: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct App {
    pub index: u64,
    pub name: String,
    pub percent: u32,
    pub muted: bool,
    pub device: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Card {
    pub name: String,
    pub label: String,
    pub modes: Vec<(String, String)>,
    pub mode: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sound {
    pub outputs: Vec<Device>,
    pub inputs: Vec<Device>,
    pub apps: Vec<App>,
    pub cards: Vec<Card>,
}

fn word(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

fn all(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn sides(value: &Value) -> Vec<u32> {
    let sides = value.as_object().into_iter().flatten();
    let percent = |side: &Value| {
        let text = side["value_percent"].as_str()?;
        text.trim().trim_end_matches('%').parse().ok()
    };
    sides.filter_map(|(_, side)| percent(side)).collect()
}

fn device(value: &Value, used: &str) -> Device {
    let name = word(&value["name"]);
    let label = word(&value["description"]);
    let port = value["active_port"].as_str();
    let mut ports = all(&value["ports"]).iter();
    let port = ports.find(|one| one["name"].as_str() == port);
    Device {
        label: if label.is_empty() {
            name.clone()
        } else {
            label
        },
        port: port.map_or(String::new(), |port| word(&port["description"])),
        index: value["index"].as_u64().unwrap_or(0),
        sides: sides(&value["volume"]),
        muted: value["mute"] == true,
        used: name == used,
        name,
    }
}

fn app(value: &Value) -> App {
    let about = &value["properties"];
    let names = ["application.name", "node.name", "media.name"].map(|key| word(&about[key]));
    let name = names.into_iter().find(|name| !name.is_empty());
    App {
        index: value["index"].as_u64().unwrap_or(0),
        name: name.unwrap_or_else(|| t("An app", &[])),
        percent: sides(&value["volume"]).into_iter().max().unwrap_or(0),
        muted: value["mute"] == true,
        device: value["sink"].as_u64().unwrap_or(0),
    }
}

fn card(value: &Value) -> Card {
    let modes = value["profiles"].as_object().into_iter().flatten();
    let there = modes.filter(|(_, mode)| mode["available"] != false);
    let names = ["device.description", "device.nick", "device.name"];
    let label = names.map(|key| word(&value["properties"][key]));
    let label = label.into_iter().find(|label| !label.is_empty());
    Card {
        name: word(&value["name"]),
        label: label.unwrap_or_else(|| t("Sound device", &[])),
        modes: there
            .map(|(name, mode)| (name.clone(), word(&mode["description"])))
            .collect(),
        mode: word(&value["active_profile"]),
    }
}

fn printed(args: &[&str]) -> Result<Value, String> {
    let words: Vec<&str> = ["--format=json"].iter().chain(args).copied().collect();
    let output = Limit::secs(ASKING)
        .most(MOST)
        .english()
        .capture(PROGRAM, &words)
        .map_err(|_| t("Sound needs pactl, which isn't installed", &[]))?;
    match output.ok() {
        true => serde_json::from_slice(&output.stdout).map_err(|error| error.to_string()),
        false => Err(t("The sound server isn't running", &[])),
    }
}

impl Device {
    pub fn percent(&self) -> u32 {
        self.sides.iter().copied().max().unwrap_or(0)
    }

    pub fn balance(&self) -> Option<i32> {
        let [left, right] = self.sides.as_slice() else {
            return None;
        };
        let (left, right) = (i64::from(*left), i64::from(*right));
        let loudest = left.max(right).max(1);
        i32::try_from((right - left) * 100 / loudest).ok()
    }

    pub fn leaning(&self, before: i32) -> i32 {
        let sides = lean(self.percent(), before);
        let near = |(one, other): (&u32, &u32)| one.abs_diff(*other) <= 1;
        let kept = self.sides.len() == sides.len() && self.sides.iter().zip(&sides).all(near);
        match kept {
            true => before,
            false => self.balance().unwrap_or(0),
        }
    }
}

impl Sound {
    pub fn read() -> Result<Sound, String> {
        let info = printed(&["info"])?;
        let found = printed(&["list"])?;
        let (out, into) = (
            word(&info["default_sink_name"]),
            word(&info["default_source_name"]),
        );
        let real = |value: &&Value| value["properties"]["device.class"] != "monitor";
        let devices = |key: &str, used: &str| {
            let listed = all(&found[key]).iter().filter(real);
            listed.map(|value| device(value, used)).collect()
        };
        Ok(Sound {
            outputs: devices("sinks", &out),
            inputs: devices("sources", &into),
            apps: all(&found["sink_inputs"]).iter().map(app).collect(),
            cards: all(&found["cards"]).iter().map(card).collect(),
        })
    }
}

impl Way {
    pub fn usual(self) -> &'static str {
        match self {
            Way::Out => "@DEFAULT_SINK@",
            Way::In => "@DEFAULT_SOURCE@",
        }
    }

    pub fn verb(self, what: &str) -> String {
        let word = match self {
            Way::Out => "sink",
            Way::In => "source",
        };
        match what {
            "default" => format!("set-default-{word}"),
            _ => format!("set-{word}-{what}"),
        }
    }
}

fn lean(percent: u32, balance: i32) -> [u32; 2] {
    let side = |less: i32| {
        let part = 100 - less.clamp(0, 100).unsigned_abs();
        (percent * part + 50) / 100
    };
    [side(balance), side(-balance)]
}

pub fn leant(percent: u32, balance: i32) -> Vec<String> {
    let sides = lean(percent, balance);
    sides.iter().map(|side| format!("{side}%")).collect()
}

fn news() -> Receiver<()> {
    let (send, given) = mpsc::channel();
    let mut command = Command::new(PROGRAM);
    command
        .arg("subscribe")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    unsafe {
        command.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            Ok(())
        });
    }
    let Ok(mut child) = command.spawn() else {
        return given;
    };
    thread::spawn(move || {
        if let Some(lines) = child.stdout.take() {
            let lines = BufReader::new(lines).lines().map_while(Result::ok);
            for _ in lines.filter(|line| !line.contains(CLIENT)) {
                if send.send(()).is_err() {
                    break;
                }
            }
        }
        let _ = child.kill();
        let _ = child.wait();
    });
    given
}

pub fn follow(teller: &Teller<Result<Sound, String>>) {
    let news = news();
    while teller.tell(Sound::read()) {
        let came = teller.wait(EVERY, |slice| match news.recv_timeout(slice) {
            Ok(()) => Ok(Some(())),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Err(io::ErrorKind::BrokenPipe.into()),
        });
        match came {
            Ok(Some(())) => while news.recv_timeout(SETTLE).is_ok() {},
            Ok(None) => {}
            Err(_) => teller.rest(EVERY),
        }
    }
}
