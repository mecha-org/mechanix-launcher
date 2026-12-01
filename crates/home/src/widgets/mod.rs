//! Home-screen widget content: implementations of the `ItemContent` trait
//! that build themselves under a `HomeItem` wrapper. Add real widgets here;
//! the placeholder card in `crate::items::content` is the minimal example.

pub(crate) mod digital_clock;

pub(crate) use digital_clock::DigitalClock;
