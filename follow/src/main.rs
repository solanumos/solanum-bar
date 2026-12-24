mod bar;
mod buses;
mod files;
mod load;
mod turns;
mod widget;

use std::io;
use std::process::ExitCode;
use std::sync::mpsc;

use solanum_common::log;

use bar::Bar;
use turns::Turns;

fn follow(bar: Bar) -> io::Result<bool> {
    let (sender, news) = mpsc::channel();
    bar.follow(sender.clone())?;
    buses::follow(&sender)?;
    load::follow(sender.clone())?;
    if let Err(error) = files::follow(sender) {
        log::warn(format_args!(
            "the bar isn't told of recordings, the focus timer or the weather: {error}"
        ));
    }
    Ok(Turns::new(bar).run(&news))
}

fn main() -> ExitCode {
    log::start("bar-follow");
    let pid = std::env::args().nth(1).and_then(|word| word.parse().ok());
    let Some(pid) = pid else {
        eprintln!("usage: follow PID");
        return ExitCode::from(2);
    };
    let bar = match Bar::of(pid) {
        Ok(bar) => bar,
        Err(error) if error.raw_os_error() == Some(libc::ESRCH) => return ExitCode::SUCCESS,
        Err(error) => {
            log::error(format_args!("the bar can't be followed: {error}"));
            return ExitCode::FAILURE;
        }
    };
    match follow(bar) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            log::error(format_args!("the bar's widgets can't be followed: {error}"));
            ExitCode::FAILURE
        }
    }
}
