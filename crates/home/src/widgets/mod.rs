//! Home-screen widget content: implementations of the `ItemContent` trait
//! that build themselves under a `HomeItem` wrapper.

pub(crate) mod app_icon;
mod cpu_usage;
pub(crate) mod daily_calendar;
pub(crate) mod digital_clock;
pub(crate) mod media_player;
pub(crate) mod monthly_calendar;
mod network_speed;
pub(crate) mod placeholder;
mod storage;
pub(crate) mod word_clock;

pub(crate) use app_icon::*;
pub(crate) use cpu_usage::CpuUsage;
pub(crate) use daily_calendar::DailyCalendar;
pub(crate) use digital_clock::DigitalClock;
pub(crate) use media_player::MediaWidget;
pub(crate) use monthly_calendar::MonthlyCalendar;
pub(crate) use network_speed::NetworkSpeed;
pub(crate) use placeholder::PlaceholderWidget;
pub(crate) use storage::Storage;
pub(crate) use word_clock::WordClock;
