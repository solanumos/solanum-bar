mod bluetooth;
mod calendar;
mod light;
mod media;
mod network;
mod notifications;
mod phone;
mod power;
mod sound;
mod vpn;
mod weather;

use std::rc::Rc;

use crate::shell::Shell;

type Build = fn(&Rc<Shell>);

const PANELS: [(&str, Build); 11] = [
    ("sound", sound::build),
    ("network", network::build),
    ("vpn", vpn::build),
    ("bluetooth", bluetooth::build),
    ("phone", phone::build),
    ("light", light::build),
    ("power", power::build),
    ("calendar", calendar::build),
    ("notifications", notifications::build),
    ("media", media::build),
    ("weather", weather::build),
];

pub fn names() -> Vec<&'static str> {
    PANELS.iter().map(|(name, _)| *name).collect()
}

pub fn find(name: &str) -> Option<Build> {
    let found = PANELS.iter().find(|(each, _)| *each == name);
    found.map(|(_, build)| *build)
}
