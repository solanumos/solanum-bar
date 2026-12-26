use std::env;
use std::ffi::CString;
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::thread;

use solanum_common::{log, paths};

use crate::widget::{News, Widget};

const DCONF: &str = ".config/dconf";
const RECORDER: &str = "wf-recorder";
const PLACED: u32 = libc::IN_CREATE | libc::IN_MOVED_TO | libc::IN_DELETE | libc::IN_MOVED_FROM;
const RUN: u32 = libc::IN_OPEN | libc::IN_CLOSE_NOWRITE;
const REPLACED: u32 = libc::IN_ATTRIB | libc::IN_DELETE_SELF | libc::IN_MOVE_SELF;
const HEAD: usize = size_of::<libc::inotify_event>();

struct Seen {
    what: u32,
    name: String,
}

struct Files {
    inotify: File,
}

pub fn focus() -> PathBuf {
    paths::state().join("focus")
}

pub fn own() -> PathBuf {
    paths::runtime().join("bar")
}

fn program(name: &str) -> Option<PathBuf> {
    let folders = env::var_os("PATH")?;
    env::split_paths(&folders)
        .map(|folder| folder.join(name))
        .find(|file| file.is_file())
}

fn events(data: &[u8]) -> Vec<Seen> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(head) = data.get(at..at + HEAD) {
        let head: libc::inotify_event = unsafe { std::ptr::read_unaligned(head.as_ptr().cast()) };
        at += HEAD;
        let name = data.get(at..at + head.len as usize).unwrap_or_default();
        at += head.len as usize;
        let name = name.split(|byte| *byte == 0).next().unwrap_or_default();
        found.push(Seen {
            what: head.mask,
            name: String::from_utf8_lossy(name).into_owned(),
        });
    }
    found
}

impl Files {
    fn open() -> io::Result<Files> {
        let inotify = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
        if inotify < 0 {
            return Err(io::Error::last_os_error());
        }
        let files = Files {
            inotify: unsafe { File::from_raw_fd(inotify) },
        };
        files.folder(&paths::state())?;
        files.others();
        files.recorder();
        Ok(files)
    }

    fn folder(&self, folder: &Path) -> io::Result<()> {
        fs::create_dir_all(folder)?;
        self.watch(folder, PLACED)
    }

    fn others(&self) {
        if let Err(error) = self.folder(&paths::home().join(DCONF)) {
            log::warn(format_args!("the bar isn't told of the text size: {error}"));
        }
        if let Err(error) = self.folder(&paths::cache()) {
            log::warn(format_args!("the bar isn't told of the weather: {error}"));
        }
        if let Err(error) = self.folder(&own()) {
            log::warn(format_args!("the bar isn't told of staying awake: {error}"));
        }
    }

    fn watch(&self, path: &Path, what: u32) -> io::Result<()> {
        let path = CString::new(path.as_os_str().as_bytes())?;
        let inotify = self.inotify.as_raw_fd();
        match unsafe { libc::inotify_add_watch(inotify, path.as_ptr(), what) } {
            0.. => Ok(()),
            _ => Err(io::Error::last_os_error()),
        }
    }

    fn recorder(&self) {
        if let Some(path) = program(RECORDER) {
            let _ = self.watch(&path, RUN | REPLACED);
        }
    }

    fn told(&self, seen: &Seen) -> Option<News> {
        match seen.name.as_str() {
            "focus" => Some(News::Changed(Widget::Focus)),
            "weather.json" => Some(News::Changed(Widget::Weather)),
            "awake" => Some(News::Changed(Widget::Awake)),
            "access" | "user" => Some(News::Settling(Widget::Access)),
            "read" => Some(News::Changed(Widget::Notifications)),
            "recording" => {
                self.recorder();
                Some(News::Settling(Widget::Recording))
            }
            "" if seen.what & libc::IN_IGNORED != 0 => {
                self.others();
                None
            }
            "" if seen.what & RUN != 0 => Some(News::Settling(Widget::Recording)),
            "" if seen.what & REPLACED != 0 => {
                self.recorder();
                None
            }
            _ => None,
        }
    }

    fn run(mut self, sender: &Sender<News>) {
        let mut buffer = [0u8; 4096];
        loop {
            let count = match self.inotify.read(&mut buffer) {
                Ok(count) => count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return,
            };
            for seen in events(&buffer[..count]) {
                let news = self.told(&seen);
                if news.is_some_and(|news| sender.send(news).is_err()) {
                    return;
                }
            }
        }
    }
}

pub fn follow(sender: Sender<News>) -> io::Result<()> {
    let files = Files::open()?;
    thread::Builder::new()
        .name(String::from("files"))
        .spawn(move || {
            files.run(&sender);
            let _ = sender.send(News::Lost);
        })?;
    Ok(())
}
