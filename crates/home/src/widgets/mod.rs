//! Home-screen widget content: implementations of the `ItemContent` trait
//! that build themselves under a `HomeItem` wrapper.

pub(crate) mod daily_calendar;
pub(crate) mod digital_clock;
pub(crate) mod monthly_calendar;
pub(crate) mod placeholder;

pub(crate) use daily_calendar::DailyCalendar;
pub(crate) use digital_clock::DigitalClock;
pub(crate) use monthly_calendar::MonthlyCalendar;
pub(crate) use placeholder::PlaceholderWidget;
