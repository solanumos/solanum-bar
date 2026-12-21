use std::rc::Rc;

use solanum_common::log;
use solanum_common::sway::ipc::WindowChange;
use solanum_common::sway::{Event, EventType, Fallible, Sway};

use crate::feed::{Teller, feed};
use crate::shell::Shell;

enum Other {
    Came(i64),
    Went(i64),
}

fn listen(teller: &Teller<Other>) -> Fallible<()> {
    for event in Sway::connect()?.events(&[EventType::Window])? {
        let Event::Window(event) = event else {
            continue;
        };
        let news = match event.change {
            WindowChange::New => Other::Came(event.container.id),
            WindowChange::Close => Other::Went(event.container.id),
            _ => continue,
        };
        if !teller.tell(news) {
            break;
        }
    }
    Ok(())
}

pub fn watch(shell: &Rc<Shell>) {
    let weak = shell.weak();
    feed(
        |teller| {
            if let Err(error) = listen(&teller) {
                log::warn(format_args!("other windows can't be seen: {error}"));
            }
        },
        move |news| {
            if let Some(shell) = weak.upgrade() {
                match news {
                    Other::Came(id) => shell.make_way(id),
                    Other::Went(id) => shell.come_back(id),
                }
            }
        },
    );
}
