#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Widget {
    Recording,
    Notifications,
    Vpn,
    Phone,
    Focus,
    Weather,
}

#[derive(Clone, Copy, Debug)]
pub enum News {
    Changed(Widget),
    Settling(Widget),
    Gone,
    Lost,
}

impl Widget {
    pub const ALL: [Widget; 6] = [
        Widget::Recording,
        Widget::Notifications,
        Widget::Vpn,
        Widget::Phone,
        Widget::Focus,
        Widget::Weather,
    ];

    pub fn signal(self) -> libc::c_int {
        let number = match self {
            Widget::Recording => 8,
            Widget::Notifications => 9,
            Widget::Vpn => 11,
            Widget::Phone => 12,
            Widget::Focus => 13,
            Widget::Weather => 10,
        };
        libc::SIGRTMIN() + number
    }
}
