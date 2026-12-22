use std::collections::HashMap;
use std::io;
use std::sync::mpsc::Sender;
use std::thread;

use solanum_common::bus::{Bus, zbus};
use solanum_common::log;
use zbus::export::futures_util::stream::{SelectAll, StreamExt};
use zbus::fdo::MonitoringProxy;
use zbus::message::Type;
use zbus::zvariant::Value;
use zbus::{Connection, MatchRule, Message, MessageStream};

use crate::widget::{News, Widget};

type Open = fn() -> io::Result<Bus>;
type Hear = fn(&Connection, &Sender<News>) -> zbus::Result<()>;

const QUEUED: usize = 64;
const COUNT: &str = "historyLength";
const PROPERTIES: &str = "PropertiesChanged";

const SESSION: [(&str, Widget); 6] = [
    (
        "type='signal',sender='org.freedesktop.Notifications',path='/org/freedesktop/Notifications',interface='org.freedesktop.DBus.Properties',member='PropertiesChanged'",
        Widget::Notifications,
    ),
    (
        "type='signal',sender='org.freedesktop.DBus',member='NameOwnerChanged',arg0='org.freedesktop.Notifications'",
        Widget::Notifications,
    ),
    (
        "type='signal',sender='org.kde.kdeconnect',interface='org.kde.kdeconnect.daemon'",
        Widget::Phone,
    ),
    (
        "type='signal',sender='org.kde.kdeconnect',interface='org.kde.kdeconnect.device'",
        Widget::Phone,
    ),
    (
        "type='signal',sender='org.kde.kdeconnect',interface='org.kde.kdeconnect.device.battery'",
        Widget::Phone,
    ),
    (
        "type='signal',sender='org.freedesktop.DBus',member='NameOwnerChanged',arg0='org.kde.kdeconnect'",
        Widget::Phone,
    ),
];

const SYSTEM: [(&str, Widget); 3] = [
    (
        "type='signal',sender='org.freedesktop.NetworkManager',path_namespace='/org/freedesktop/NetworkManager/ActiveConnection'",
        Widget::Vpn,
    ),
    (
        "type='signal',sender='org.freedesktop.NetworkManager',path_namespace='/org/freedesktop/NetworkManager/Settings'",
        Widget::Vpn,
    ),
    (
        "type='signal',sender='org.freedesktop.DBus',member='NameOwnerChanged',arg0='org.freedesktop.NetworkManager'",
        Widget::Vpn,
    ),
];

const ASKED: [&str; 2] = [
    "type='method_call',interface='org.dunstproject.cmd0',member='RuleEnable'",
    "type='method_call',interface='org.dunstproject.cmd0',member='ConfigReload'",
];

fn counts(message: &Message) -> bool {
    let header = message.header();
    if header.member().is_none_or(|member| member != PROPERTIES) {
        return true;
    }
    let body = message.body();
    let read = body.deserialize::<(&str, HashMap<&str, Value>, Vec<&str>)>();
    read.is_ok_and(|(_, changed, _)| changed.contains_key(COUNT))
}

async fn listen(
    connection: &Connection,
    rules: &[(&'static str, Widget)],
    sender: &Sender<News>,
) -> zbus::Result<()> {
    let mut all = SelectAll::new();
    for (rule, widget) in rules {
        let rule = MatchRule::try_from(*rule)?;
        let stream = MessageStream::for_match_rule(rule, connection, Some(QUEUED)).await?;
        let widget = *widget;
        all.push(stream.map(move |message| (widget, message)));
    }
    while let Some((widget, message)) = all.next().await {
        let news = widget != Widget::Notifications || counts(&message?);
        if news && sender.send(News::Changed(widget)).is_err() {
            break;
        }
    }
    Ok(())
}

async fn overhear(connection: &Connection, sender: &Sender<News>) -> zbus::Result<()> {
    let rules: Vec<MatchRule> = ASKED
        .into_iter()
        .map(MatchRule::try_from)
        .collect::<zbus::Result<_>>()?;
    let monitoring = MonitoringProxy::new(connection).await?;
    monitoring.become_monitor(&rules, 0).await?;
    let mut stream = MessageStream::from(connection);
    while let Some(message) = stream.next().await {
        let asked = message?.message_type() == Type::MethodCall;
        if asked && sender.send(News::Changed(Widget::Notifications)).is_err() {
            break;
        }
    }
    Ok(())
}

fn session(connection: &Connection, sender: &Sender<News>) -> zbus::Result<()> {
    zbus::block_on(listen(connection, &SESSION, sender))
}

fn quiet(connection: &Connection, sender: &Sender<News>) -> zbus::Result<()> {
    zbus::block_on(overhear(connection, sender))
}

fn system(connection: &Connection, sender: &Sender<News>) -> zbus::Result<()> {
    zbus::block_on(listen(connection, &SYSTEM, sender))
}

fn apart(name: &str, open: Open, hear: Hear, sender: Sender<News>) -> io::Result<()> {
    let which = name.to_string();
    let work = move || {
        let bus = match open() {
            Ok(bus) => bus,
            Err(error) => {
                log::warn(format_args!("no {which} to follow: {error}"));
                return;
            }
        };
        if let Err(error) = hear(bus.connection(), &sender) {
            log::warn(format_args!("the {which} stopped: {error}"));
        }
        let _ = sender.send(News::Lost);
    };
    let named = thread::Builder::new().name(name.to_string());
    named.spawn(work).map(drop)
}

pub fn follow(sender: &Sender<News>) -> io::Result<()> {
    apart("session bus", Bus::session, session, sender.clone())?;
    apart("session bus", Bus::session, quiet, sender.clone())?;
    apart("system bus", Bus::system, system, sender.clone())
}
