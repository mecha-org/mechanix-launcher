use mecha_wayland::prelude::*;

pub struct OsdBuilder;

pub struct Osd;
impl Build for OsdBuilder {
    type Widget = Osd;
}

impl Widget for Osd {
    type Builder = OsdBuilder;

    fn build(_: OsdBuilder, me: Handle<Self>, s: &mut Spawner<'_, Self>) -> Self {
        Self {}
    }
}
