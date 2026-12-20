use solanum_common::config::Options;
use solanum_common::look::gtk::prelude::*;
use solanum_common::look::gtk::{self, cairo};
use solanum_common::paths;
use solanum_common::sway::Sway;

pub const WIDTH: i32 = 440;
const FRAME: i32 = WIDTH + 4;
const EDGE: i32 = 8;
const REACH: f64 = 40.0;
const LEAST: i32 = 240;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Top,
    Bottom,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Room {
    pub width: i32,
    pub height: i32,
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub side: Side,
    pub along: Option<f64>,
}

fn at_the_bottom() -> bool {
    let options = Options::new("bar", paths::yours("bar").join("options"));
    options.is_on("bottom.jsonc")
}

impl Room {
    pub fn read() -> Option<Room> {
        let mut sway = Sway::connect().ok()?;
        let space = sway
            .workspaces()
            .ok()?
            .into_iter()
            .find(|one| one.focused)?;
        let mut outputs = sway.outputs().ok()?.into_iter();
        let output = outputs.find(|one| one.name == space.output)?;
        let (screen, free) = (output.rect, space.rect);
        Some(Room {
            width: screen.width,
            height: screen.height,
            left: free.x - screen.x,
            top: free.y - screen.y,
            right: screen.x + screen.width - free.x - free.width,
            bottom: screen.y + screen.height - free.y - free.height,
        })
    }

    fn inset(&self, side: Side) -> i32 {
        let inset = match side {
            Side::Top => self.top,
            Side::Bottom => self.bottom,
            Side::Left => self.left,
            Side::Right => self.right,
        };
        inset.max(EDGE)
    }

    fn usual(&self) -> Side {
        if self.left > self.right + EDGE {
            Side::Left
        } else if self.right > self.left + EDGE {
            Side::Right
        } else if self.bottom > self.top || at_the_bottom() {
            Side::Bottom
        } else {
            Side::Top
        }
    }

    pub fn spot(&self, pointer: Option<(f64, f64)>) -> Spot {
        let under = pointer.and_then(|(x, y)| {
            let (width, height) = (f64::from(self.width), f64::from(self.height));
            let bands = [
                (Side::Top, y < f64::from(self.top), x),
                (Side::Bottom, y >= height - f64::from(self.bottom), x),
                (Side::Left, x < f64::from(self.left), y),
                (Side::Right, x >= width - f64::from(self.right), y),
            ];
            bands.into_iter().find(|(_, inside, _)| *inside)
        });
        match under {
            Some((side, _, along)) => Spot {
                side,
                along: Some(along),
            },
            None => Spot {
                side: self.usual(),
                along: None,
            },
        }
    }

    pub fn tallest(&self, spot: Spot) -> i32 {
        let free = match spot.side {
            Side::Top | Side::Bottom => {
                self.height - self.inset(Side::Top) - self.inset(Side::Bottom)
            }
            Side::Left | Side::Right => {
                let along = spot.along.unwrap_or(0.0);
                let nearest = along.min(f64::from(self.height) - along);
                self.height - (nearest - REACH).max(0.0) as i32 - 2 * EDGE
            }
        };
        free.max(LEAST)
    }

    pub fn bar(&self, spot: Spot) -> cairo::RectangleInt {
        let (width, height) = (self.width, self.height);
        match spot.side {
            Side::Top => cairo::RectangleInt::new(0, 0, width, self.top),
            Side::Bottom => cairo::RectangleInt::new(0, height - self.bottom, width, self.bottom),
            Side::Left => cairo::RectangleInt::new(0, 0, self.left, height),
            Side::Right => cairo::RectangleInt::new(width - self.right, 0, self.right, height),
        }
    }

    pub fn put(&self, panel: &gtk::Box, spot: Spot) {
        let inset = self.inset(spot.side);
        match spot.side {
            Side::Top => {
                panel.set_valign(gtk::Align::Start);
                panel.set_margin_top(inset);
            }
            Side::Bottom => {
                panel.set_valign(gtk::Align::End);
                panel.set_margin_bottom(inset);
            }
            Side::Left => {
                panel.set_halign(gtk::Align::Start);
                panel.set_margin_start(inset);
            }
            Side::Right => {
                panel.set_halign(gtk::Align::End);
                panel.set_margin_end(inset);
            }
        }
        match spot.side {
            Side::Top | Side::Bottom => self.across(panel, spot.along),
            Side::Left | Side::Right => self.down(panel, spot.along),
        }
    }

    fn across(&self, panel: &gtk::Box, along: Option<f64>) {
        let Some(along) = along else {
            panel.set_halign(gtk::Align::End);
            panel.set_margin_end(self.inset(Side::Right));
            return;
        };
        let furthest = (self.width - FRAME - EDGE).max(EDGE);
        let start = along as i32 - FRAME / 2;
        panel.set_halign(gtk::Align::Start);
        panel.set_margin_start(start.clamp(EDGE, furthest));
    }

    fn down(&self, panel: &gtk::Box, along: Option<f64>) {
        let height = f64::from(self.height);
        let along = along.unwrap_or(height);
        if along < height / 2.0 {
            panel.set_valign(gtk::Align::Start);
            panel.set_margin_top(((along - REACH) as i32).max(EDGE));
        } else {
            panel.set_valign(gtk::Align::End);
            panel.set_margin_bottom(((height - along - REACH) as i32).max(EDGE));
        }
    }
}
