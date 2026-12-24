use std::path::PathBuf;
use std::rc::Rc;

use solanum_common::bus::Bus;
use solanum_common::bus::dunst::{Dunst, Notice, Urgency};
use solanum_common::log;
use solanum_common::look::gtk::prelude::*;
use solanum_common::look::gtk::{self, gio};

use crate::feed::later;
use crate::shell::Shell;

pub fn choose(
    shell: &Rc<Shell>,
    title: &str,
    patterns: &[&str],
    chosen: impl FnOnce(Rc<Shell>, Vec<PathBuf>) + 'static,
) {
    let dialog = gtk::FileDialog::builder().title(title).build();
    if !patterns.is_empty() {
        let filter = gtk::FileFilter::new();
        patterns
            .iter()
            .for_each(|pattern| filter.add_pattern(pattern));
        dialog.set_default_filter(Some(&filter));
    }
    shell.hide();
    let shell = shell.clone();
    dialog.open_multiple(
        None::<&gtk::Window>,
        gio::Cancellable::NONE,
        move |picked| {
            let files = picked.map_or(Vec::new(), |list| {
                let files = list.iter::<gio::File>().flatten();
                files.filter_map(|file| file.path()).collect()
            });
            match files.is_empty() {
                true => shell.close(),
                false => chosen(shell, files),
            }
        },
    );
}

pub fn tell(shell: Rc<Shell>, app: &str, done: Result<String, String>) {
    let urgency = match done {
        Ok(_) => Urgency::Normal,
        Err(_) => Urgency::Critical,
    };
    let (Ok(words) | Err(words)) = done;
    let notice = Notice::new(app, app, &words).urgency(urgency);
    later(
        move || Dunst::new(&Bus::session()?).notify(&notice),
        move |done| {
            if let Err(error) = done {
                log::warn(format_args!("{words}, but no notification: {error}"));
            }
            shell.close();
        },
    );
}
