use std::fs;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::PathBuf;
use std::ptr;
use std::sync::mpsc::Sender;
use std::thread;

use bar_signals::takes;
use solanum_common::paths;

use crate::widget::{News, Widget};

const RELOADING: u64 = 200;

pub struct Bar {
    process: PathBuf,
    handle: OwnedFd,
}

fn hundredths(text: &str) -> Option<u64> {
    let word = text.split_whitespace().next()?;
    word.replace('.', "").parse().ok()
}

fn reloading() -> bool {
    let read = |path: PathBuf| fs::read_to_string(path).ok();
    let told = read(paths::runtime().join("bar/reloaded")).and_then(|text| hundredths(&text));
    let now = read(PathBuf::from("/proc/uptime")).and_then(|text| hundredths(&text));
    told.zip(now)
        .is_some_and(|(told, now)| now < told + RELOADING)
}

impl Bar {
    pub fn of(pid: libc::pid_t) -> io::Result<Bar> {
        let handle = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
        match RawFd::try_from(handle) {
            Ok(handle) if handle >= 0 => Ok(Bar {
                process: PathBuf::from(format!("/proc/{pid}")),
                handle: unsafe { OwnedFd::from_raw_fd(handle) },
            }),
            _ => Err(io::Error::last_os_error()),
        }
    }

    pub fn tell(&self, widget: Widget) -> bool {
        let signal = widget.signal();
        if reloading() || !takes(&self.process, signal) {
            return false;
        }
        let handle = self.handle.as_raw_fd();
        let info: *const libc::siginfo_t = ptr::null();
        unsafe { libc::syscall(libc::SYS_pidfd_send_signal, handle, signal, info, 0) == 0 }
    }

    pub fn follow(&self, sender: Sender<News>) -> io::Result<()> {
        let handle = self.handle.try_clone()?;
        thread::Builder::new()
            .name(String::from("bar"))
            .spawn(move || {
                let mut poll = libc::pollfd {
                    fd: handle.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                };
                while unsafe { libc::poll(&mut poll, 1, -1) } < 0
                    && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted
                {
                }
                let _ = sender.send(News::Gone);
            })?;
        Ok(())
    }
}
