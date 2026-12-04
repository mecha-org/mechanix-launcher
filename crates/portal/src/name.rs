//! Owning the backend's name, [`BUS_NAME`].
//!
//! Asked for once, without queueing: if another process (a second
//! launcher, say) already holds it, that one keeps it, and this is logged.

use mecha_wayland::prelude::*;

use crate::BUS_NAME;

/// `RequestName`'s answer when the name is now ours.
const PRIMARY_OWNER: u32 = 1;

struct NameRequest(CallId);
impl Resource for NameRequest {}

pub(crate) fn install(app: &mut App, bus: BusId) {
    let call = {
        let mut dbus = app.resource_mut::<DBus>();
        let Some(mut b) = dbus.bus(bus) else {
            tracing::error!("portal: the session bus is not connected, no portal backend");
            return;
        };
        b.request_name(BUS_NAME, NameFlags::DO_NOT_QUEUE)
    };
    app.insert_resource(NameRequest(call));
    app.system(on_reply);
}

fn on_reply(app: &mut App, e: &MethodReply) {
    if app.resource::<NameRequest>().0 != e.call {
        return;
    }
    let code = e
        .result
        .as_ref()
        .map_err(|error| format!("{error:?}"))
        .and_then(|msg| msg.body::<(u32,)>().map_err(|error| format!("{error:?}")));
    match code {
        Ok((PRIMARY_OWNER,)) => tracing::info!("portal: serving as {BUS_NAME}"),
        Ok((code,)) => tracing::warn!("portal: {BUS_NAME} is taken (RequestName answered {code})"),
        Err(error) => tracing::error!("portal: asking for {BUS_NAME}: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use dbus::fake::FakeBus;

    use super::*;

    #[test]
    fn installing_asks_for_the_name_without_queueing() {
        let mut bus = FakeBus::new();
        bus.auto_daemon = false;
        install(&mut bus.app, BusId::Session);
        bus.turn();
        let call = bus.expect_call("RequestName");
        assert_eq!(
            call.body::<(String, u32)>().unwrap(),
            (BUS_NAME.to_string(), NameFlags::DO_NOT_QUEUE.0)
        );
    }
}
