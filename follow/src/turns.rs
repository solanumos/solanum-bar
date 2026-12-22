use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use crate::bar::{Bar, Still};
use crate::files;
use crate::widget::{News, Widget};

const STARTING: Duration = Duration::from_secs(3);
const SETTLE: Duration = Duration::from_millis(50);
const EVERY: Duration = Duration::from_secs(1);
const NEVER: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Clone, Copy, Default)]
struct Turn {
    told: Option<Instant>,
    due: Option<Instant>,
    again: bool,
}

pub struct Turns {
    bar: Bar,
    from: Instant,
    turns: [Turn; Widget::ALL.len()],
}

impl Turns {
    pub fn new(bar: Bar) -> Turns {
        let from = Instant::now() + STARTING;
        let turn = Turn {
            due: Some(from),
            ..Turn::default()
        };
        Turns {
            bar,
            from,
            turns: [turn; Widget::ALL.len()],
        }
    }

    fn want(&mut self, widget: Widget, again: bool) {
        let turn = &mut self.turns[widget as usize];
        turn.again |= again;
        let soon = (Instant::now() + SETTLE).max(self.from);
        let next = turn.told.map_or(soon, |told| soon.max(told + EVERY));
        turn.due = Some(turn.due.map_or(next, |due| due.min(next)));
    }

    fn tell(&mut self) {
        let now = Instant::now();
        if !self
            .turns
            .iter()
            .any(|turn| turn.due.is_some_and(|due| due <= now))
        {
            return;
        }
        let mut still = Still::now();
        for (widget, turn) in Widget::ALL.into_iter().zip(&mut self.turns) {
            if turn.due.take_if(|due| *due <= now).is_none() {
                continue;
            }
            let told = still
                .as_mut()
                .is_some_and(|still| self.bar.tell(still, widget));
            if told {
                turn.told = Some(now);
            }
            let ticks = widget == Widget::Focus && files::focus().exists();
            if !told || std::mem::take(&mut turn.again) || ticks {
                turn.due = Some(now + EVERY);
            }
        }
    }

    pub fn run(mut self, news: &Receiver<News>) -> bool {
        loop {
            let next = self.turns.iter().filter_map(|turn| turn.due).min();
            let wait = next.map_or(NEVER, |next| next.saturating_duration_since(Instant::now()));
            match news.recv_timeout(wait) {
                Ok(News::Changed(widget)) => self.want(widget, false),
                Ok(News::Settling(widget)) => self.want(widget, true),
                Ok(News::Gone) => return true,
                Ok(News::Lost) | Err(RecvTimeoutError::Disconnected) => return false,
                Err(RecvTimeoutError::Timeout) => {}
            }
            self.tell();
        }
    }
}
