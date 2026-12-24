use std::io;
use std::sync::atomic::{AtomicBool, Ordering};

use solanum_common::run;

use crate::shell::there;

const RENDERER: &str = "GSK_RENDERER";

static CHOSEN: AtomicBool = AtomicBool::new(false);

pub fn choose() {
    if std::env::var_os(RENDERER).is_none() {
        unsafe { std::env::set_var(RENDERER, "cairo") };
        CHOSEN.store(true, Ordering::Relaxed);
    }
}

pub fn detach(program: &str, args: &[&str]) -> io::Result<()> {
    if !CHOSEN.load(Ordering::Relaxed) || !there(program) {
        return run::detach(program, args);
    }
    let words = [&["-u", RENDERER, program], args].concat();
    run::detach("env", &words)
}
