//! Nodes into devices, one per physical device, with what each node
//! adds or takes away as [`Change`]s. Pure.

use crate::classify::NodeInfo;
use crate::types::{Bus, DeviceId, InputDevice, InputDevices, InputNode, Kind};

/// A device gained its first, or lost its last, node of a kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Change {
    /// As it is after.
    Attached(InputDevice, Kind),
    /// As it was before.
    Detached(InputDevice, Kind),
}

impl InputDevices {
    /// The physical key and kind `syspath` is known under.
    pub(crate) fn node(&self, syspath: &str) -> Option<(&str, Kind)> {
        self.list.iter().find_map(|e| {
            let n = e.nodes.iter().find(|n| n.syspath == syspath)?;
            Some((e.key.as_str(), n.kind))
        })
    }

    /// Add `node`, of `kind`, to the device that has `key`, or a new
    /// one. A node known already as the same changes nothing; one known
    /// otherwise moves.
    pub(crate) fn add_node(&mut self, node: &NodeInfo, key: String, kind: Kind) -> Vec<Change> {
        if self.node(&node.syspath) == Some((key.as_str(), kind)) {
            return Vec::new();
        }
        let mut changes = self.forget_node(&node.syspath);
        let input = InputNode {
            syspath: node.syspath.clone(),
            devnode: node.devnode.clone(),
            kind,
        };
        let at = match self.list.iter().position(|e| e.key == key) {
            Some(at) => at,
            None => {
                self.next_id += 1;
                self.list.push(InputDevice {
                    id: DeviceId(self.next_id),
                    name: node.name.clone(),
                    bus: Bus::from_raw(node.bustype),
                    vendor: node.vendor,
                    product: node.product,
                    nodes: Vec::new(),
                    key,
                });
                self.list.len() - 1
            }
        };
        let device = &mut self.list[at];
        let new_kind = !device.is(kind);
        device.nodes.push(input);
        if new_kind {
            changes.push(Change::Attached(device.clone(), kind));
        }
        changes
    }

    /// Forget `syspath`. Its device goes with its last node.
    pub(crate) fn forget_node(&mut self, syspath: &str) -> Vec<Change> {
        let Some(at) = self
            .list
            .iter()
            .position(|e| e.nodes.iter().any(|n| n.syspath == syspath))
        else {
            return Vec::new();
        };
        let before = self.list[at].clone();
        let device = &mut self.list[at];
        let kind = device
            .nodes
            .iter()
            .find(|n| n.syspath == syspath)
            .map(|n| n.kind)
            .expect("the node is the device's");
        device.nodes.retain(|n| n.syspath != syspath);
        let last_of_kind = !device.is(kind);
        if device.nodes.is_empty() {
            self.list.remove(at);
        }
        if last_of_kind {
            vec![Change::Detached(before, kind)]
        } else {
            Vec::new()
        }
    }

    /// Every node known, for a rescan to find the ones that went.
    pub(crate) fn syspaths(&self) -> Vec<String> {
        self.list
            .iter()
            .flat_map(|e| e.nodes.iter().map(|n| n.syspath.clone()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classify::physical_key;
    use crate::classify::tests::{bt_pad, usb_keyboard};

    fn add(ext: &mut InputDevices, node: &NodeInfo, kind: Kind) -> Vec<Change> {
        ext.add_node(node, physical_key(node), kind)
    }

    fn kinds(changes: &[Change]) -> Vec<(bool, DeviceId, Kind)> {
        changes
            .iter()
            .map(|c| match c {
                Change::Attached(e, k) => (true, e.id, *k),
                Change::Detached(e, k) => (false, e.id, *k),
            })
            .collect()
    }

    #[test]
    fn a_keyboards_two_nodes_are_one_device() {
        let mut ext = InputDevices::default();
        let first = add(&mut ext, &usb_keyboard(18, 0), Kind::Keyboard);
        let second = add(&mut ext, &usb_keyboard(23, 2), Kind::Keyboard);
        assert_eq!(kinds(&first), [(true, DeviceId(1), Kind::Keyboard)]);
        assert!(second.is_empty(), "{second:?}");
        assert_eq!(ext.iter().count(), 1);
        assert_eq!(ext.list[0].nodes.len(), 2);

        assert!(ext.forget_node(&usb_keyboard(18, 0).syspath).is_empty());
        assert!(ext.has(Kind::Keyboard));
        let gone = ext.forget_node(&usb_keyboard(23, 2).syspath);
        assert_eq!(kinds(&gone), [(false, DeviceId(1), Kind::Keyboard)]);
        assert!(ext.iter().next().is_none());
    }

    #[test]
    fn a_second_kind_on_one_device_is_attached_by_itself() {
        let mut ext = InputDevices::default();
        add(&mut ext, &usb_keyboard(18, 0), Kind::Keyboard);
        let pad = add(&mut ext, &usb_keyboard(23, 1), Kind::Gamepad);
        assert_eq!(kinds(&pad), [(true, DeviceId(1), Kind::Gamepad)]);
        let Change::Attached(e, _) = &pad[0] else {
            unreachable!()
        };
        assert!(e.is(Kind::Keyboard) && e.is(Kind::Gamepad));
        let left = ext.forget_node(&usb_keyboard(23, 1).syspath);
        assert_eq!(kinds(&left), [(false, DeviceId(1), Kind::Gamepad)]);
        assert!(ext.has(Kind::Keyboard) && !ext.has(Kind::Gamepad));
    }

    #[test]
    fn plugged_in_again_it_is_a_new_device() {
        let mut ext = InputDevices::default();
        let pad = bt_pad(20, true, false, false);
        add(&mut ext, &pad, Kind::Gamepad);
        ext.forget_node(&pad.syspath);
        let again = add(&mut ext, &pad, Kind::Gamepad);
        assert_eq!(kinds(&again), [(true, DeviceId(2), Kind::Gamepad)]);
    }

    #[test]
    fn a_node_added_twice_changes_nothing_the_second_time() {
        let mut ext = InputDevices::default();
        let node = usb_keyboard(18, 0);
        add(&mut ext, &node, Kind::Keyboard);
        let before = ext.clone();
        assert!(add(&mut ext, &node, Kind::Keyboard).is_empty());
        assert_eq!(before, ext);
        // Known as another kind now (a rule changed): it moves.
        let moved = add(&mut ext, &node, Kind::Gamepad);
        assert_eq!(
            kinds(&moved),
            [
                (false, DeviceId(1), Kind::Keyboard),
                (true, DeviceId(2), Kind::Gamepad)
            ]
        );
    }

    #[test]
    fn two_pads_are_two_devices() {
        let mut ext = InputDevices::default();
        let a = bt_pad(20, true, false, false);
        let mut b = bt_pad(30, true, false, false);
        b.uniq = "a4:ae:12:00:00:02".into();
        b.parent = Some("/sys/devices/virtual/misc/uhid/0005:054C:09CC.0008".into());
        add(&mut ext, &a, Kind::Gamepad);
        add(&mut ext, &b, Kind::Gamepad);
        assert_eq!(ext.of(Kind::Gamepad).count(), 2);
        assert_eq!(ext.syspaths().len(), 2);
    }
}
