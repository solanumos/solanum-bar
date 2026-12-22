#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Widget {
    Recording,
    Notifications,
    Vpn,
    Phone,
    Focus,
}

#[derive(Clone, Copy, Debug)]
pub enum News {
    Changed(Widget),
    Settling(Widget),
    Gone,
    Lost,
}

impl Widget {
    pub const ALL: [Widget; 5] = [
        Widget::Recording,
        Widget::Notifications,
        Widget::Vpn,
        Widget::Phone,
        Widget::Focus,
    ];

    pub fn signal(self) -> libc::c_int {
        let number = match self {
            Widget::Recording => 8,
            Widget::Notifications => 9,
            Widget::Vpn => 11,
            Widget::Phone => 12,
            Widget::Focus => 13,
        };
        libc::SIGRTMIN() + number
    }
}
