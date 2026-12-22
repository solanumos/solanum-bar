use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;

use solanum_common::paths;

use crate::widget::{News, Widget};

const RELOADING: u64 = 200;
const DRAWN: Duration = Duration::from_millis(150);
const LOOK: Duration = Duration::from_secs(1);

pub struct Still {
    lock: Option<File>,
    told: bool,
}

pub struct Bar {
    pid: libc::pid_t,
    process: PathBuf,
    handle: Option<OwnedFd>,
}

fn hundredths(text: &str) -> Option<u64> {
    let word = text.split_whitespace().next()?;
    word.replace('.', "").parse().ok()
}

fn reloaded() -> PathBuf {
    paths::runtime().join("bar/reloaded")
}

fn reloading() -> bool {
    let read = |path: PathBuf| fs::read_to_string(path).ok();
    let told = read(reloaded()).and_then(|text| hundredths(&text));
    let now = read(PathBuf::from("/proc/uptime")).and_then(|text| hundredths(&text));
    told.zip(now)
        .is_some_and(|(told, now)| now < told + RELOADING)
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

fn ended(handle: &OwnedFd) {
    let mut poll = libc::pollfd {
        fd: handle.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    while unsafe { libc::poll(&mut poll, 1, -1) } < 0
        && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted
    {}
}

impl Still {
    pub fn now() -> Option<Still> {
        let path = reloaded();
        if let Some(folder) = path.parent() {
            let _ = fs::create_dir_all(folder);
        }
        let lock = OpenOptions::new().append(true).create(true).open(path).ok();
        let free = lock.as_ref().is_none_or(|lock| {
            let how = libc::LOCK_EX | libc::LOCK_NB;
            unsafe { libc::flock(lock.as_raw_fd(), how) == 0 }
        });
        let still = Still { lock, told: false };
        (free && !reloading()).then_some(still)
    }
}

impl Drop for Still {
    fn drop(&mut self) {
        if self.told && self.lock.is_some() {
            thread::sleep(DRAWN);
        }
    }
}

impl Bar {
    pub fn of(pid: libc::pid_t) -> io::Result<Bar> {
        let handle = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
        let error = io::Error::last_os_error();
        let handle = match RawFd::try_from(handle) {
            Ok(handle) if handle >= 0 => Some(unsafe { OwnedFd::from_raw_fd(handle) }),
            _ if error.raw_os_error() == Some(libc::ENOSYS) => None,
            _ => return Err(error),
        };
        Ok(Bar {
            pid,
            process: PathBuf::from(format!("/proc/{pid}")),
            handle,
        })
    }

    fn signal(&self, signal: libc::c_int) -> bool {
        let Some(handle) = &self.handle else {
            return unsafe { libc::kill(self.pid, signal) } == 0;
        };
        let handle = handle.as_raw_fd();
        let info: *const libc::siginfo_t = ptr::null();
        unsafe { libc::syscall(libc::SYS_pidfd_send_signal, handle, signal, info, 0) == 0 }
    }

    pub fn tell(&self, still: &mut Still, widget: Widget) -> bool {
        let signal = widget.signal();
        let told = takes(&self.process, signal) && self.signal(signal);
        still.told |= told;
        told
    }

    pub fn follow(&self, sender: Sender<News>) -> io::Result<()> {
        let handle = self.handle.as_ref().map(OwnedFd::try_clone).transpose()?;
        let process = self.process.clone();
        thread::Builder::new()
            .name(String::from("bar"))
            .spawn(move || {
                match handle {
                    Some(handle) => ended(&handle),
                    None => {
                        while process.exists() {
                            thread::sleep(LOOK);
                        }
                    }
                }
                let _ = sender.send(News::Gone);
            })?;
        Ok(())
    }
}
