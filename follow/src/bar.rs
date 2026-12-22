use std::fs;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::PathBuf;
use std::ptr;
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;

use bar_signals::takes;
use solanum_common::paths;

use crate::widget::{News, Widget};

const RELOADING: u64 = 200;
const LOOK: Duration = Duration::from_secs(1);

pub struct Bar {
    pid: libc::pid_t,
    process: PathBuf,
    handle: Option<OwnedFd>,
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

    pub fn tell(&self, widget: Widget) -> bool {
        let signal = widget.signal();
        if reloading() || !takes(&self.process, signal) {
            return false;
        }
        let Some(handle) = &self.handle else {
            return unsafe { libc::kill(self.pid, signal) } == 0;
        };
        let handle = handle.as_raw_fd();
        let info: *const libc::siginfo_t = ptr::null();
        unsafe { libc::syscall(libc::SYS_pidfd_send_signal, handle, signal, info, 0) == 0 }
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
