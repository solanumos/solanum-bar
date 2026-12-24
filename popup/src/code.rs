use solanum_common::look::gtk;
use solanum_common::look::gtk::prelude::*;

const SIZE: i32 = 240;
const QUIET: usize = 4;

pub fn draw(rows: Vec<String>) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::builder()
        .content_width(SIZE)
        .content_height(SIZE)
        .halign(gtk::Align::Center)
        .build();
    area.add_css_class("code");
    area.set_draw_func(move |_, cr, width, height| {
        cr.set_source_rgb(1.0, 1.0, 1.0);
        let _ = cr.paint();
        cr.set_source_rgb(0.0, 0.0, 0.0);
        let cells = rows.len() + 2 * QUIET;
        let cell = (width.min(height) / i32::try_from(cells).unwrap_or(1).max(1)).max(1);
        let edge = (width.min(height) - cell * cells as i32) / 2;
        for (y, row) in rows.iter().enumerate() {
            for (x, _) in row.bytes().enumerate().filter(|(_, dark)| *dark == b'1') {
                let at = |at: usize| f64::from(edge + cell * (at + QUIET) as i32);
                cr.rectangle(at(x), at(y), cell.into(), cell.into());
            }
        }
        let _ = cr.fill();
    });
    area
}
