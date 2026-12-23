use std::cell::Cell;
use std::io;
use std::rc::Rc;
use std::thread;
use std::time::{Duration, Instant};

use futures_channel::mpsc;
use futures_util::StreamExt;
use solanum_common::bus::Watch;
use solanum_common::log;
use solanum_common::look::gtk::prelude::*;
use solanum_common::look::gtk::{gio, glib};

const SETTLE: Duration = Duration::from_millis(60);
const LONGEST: Duration = Duration::from_millis(400);
const PATIENCE: Duration = Duration::from_secs(330);
const SLICE: Duration = Duration::from_millis(500);

thread_local! {
    static JOBS: Cell<usize> = const { Cell::new(0) };
}

pub struct Teller<T>(mpsc::UnboundedSender<T>);

impl<T> Teller<T> {
    pub fn tell(&self, news: T) -> bool {
        self.0.unbounded_send(news).is_ok()
    }

    pub fn wait<N>(
        &self,
        long: Duration,
        mut next: impl FnMut(Duration) -> io::Result<Option<N>>,
    ) -> io::Result<Option<N>> {
        let until = Instant::now() + long;
        while !self.0.is_closed() {
            let left = until.saturating_duration_since(Instant::now());
            let news = next(left.min(SLICE))?;
            if news.is_some() || left.is_zero() {
                return Ok(news);
            }
        }
        Ok(None)
    }

    pub fn rest(&self, long: Duration) {
        let _ = self.wait(long, |slice| {
            thread::sleep(slice);
            Ok(None::<()>)
        });
    }
}

pub fn stream<T: Send + 'static>(
    read: impl FnOnce(Teller<T>) + Send + 'static,
    show: impl Fn(T) + 'static,
) -> glib::JoinHandle<()> {
    let (send, mut given) = mpsc::unbounded();
    let reader = thread::Builder::new().name("feed".to_string());
    if let Err(error) = reader.spawn(move || read(Teller(send))) {
        log::error(format_args!("the panel can't be kept up to date: {error}"));
    }
    glib::spawn_future_local(async move {
        while let Some(news) = given.next().await {
            show(news);
        }
    })
}

fn stay() -> impl FnOnce() {
    let held = Rc::new(Cell::new(gio::Application::default().map(|app| app.hold())));
    let end = Rc::new(Cell::new(None));
    let (late, own) = (held.clone(), end.clone());
    let id = glib::timeout_add_local_once(PATIENCE, move || {
        own.take();
        late.take();
    });
    end.set(Some(id));
    move || {
        held.take();
        if let Some(id) = end.take() {
            id.remove();
        }
    }
}

pub fn later<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(T) + 'static,
) {
    JOBS.with(|jobs| jobs.set(jobs.get() + 1));
    let leave = stay();
    glib::spawn_future_local(async move {
        let result = gio::spawn_blocking(work).await;
        JOBS.with(|jobs| jobs.set(jobs.get() - 1));
        match result {
            Ok(result) => done(result),
            Err(_) => log::error("a job for the panel ended early"),
        }
        leave();
    });
}

pub fn working() -> bool {
    JOBS.with(|jobs| jobs.get() > 0)
}

fn settle(watch: &mut Watch) {
    let until = Instant::now() + LONGEST;
    while Instant::now() < until {
        if !matches!(watch.wait(SETTLE), Ok(Some(_))) {
            return;
        }
    }
}

pub fn follow<T>(
    teller: &Teller<T>,
    every: Duration,
    open: impl Fn() -> io::Result<Watch>,
    mut read: impl FnMut() -> T,
) {
    let mut watch = open().ok();
    while teller.tell(read()) {
        let news = watch
            .as_mut()
            .map(|watch| teller.wait(every, |slice| watch.wait(slice)));
        match news {
            Some(Ok(Some(_))) => {
                if let Some(watch) = watch.as_mut() {
                    settle(watch);
                }
            }
            Some(Ok(None)) => {}
            Some(Err(_)) | None => {
                teller.rest(every);
                watch = open().ok();
            }
        }
    }
}
