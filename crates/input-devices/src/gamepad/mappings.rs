//! [`GamepadMappings`]: every SDL mapping known, in layers. A pad takes
//! the mapping of the highest layer that has one for it; a pad none has
//! one for reads by the kernel's layout.
//!
//! - [`MappingLayer::Database`]: SDL's controller database, from
//!   [`DATABASE`] and the file `SDL_GAMECONTROLLERCONFIG_FILE` names.
//! - [`MappingLayer::Environment`]: `SDL_GAMECONTROLLERCONFIG`, a mapping
//!   a line, as SDL games read it.
//! - [`MappingLayer::User`]: the user's own, which settings set (with
//!   [`GamepadMappings::set`]); empty until they do.
//!
//! Every pad is mapped again when the resource changes.

use super::guid::Guid;
use super::mapping::{Mapping, parse_mappings};

/// Where the system's copy of SDL's controller database goes. The package
/// installs the one vendored in `resources/gamecontrollerdb/`.
pub const DATABASE: &str = "/usr/share/mechanix/gamecontrollerdb.txt";

/// Where a mapping comes from, lowest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MappingLayer {
    Database,
    Environment,
    User,
}

impl MappingLayer {
    const ALL: [MappingLayer; 3] = [
        MappingLayer::Database,
        MappingLayer::Environment,
        MappingLayer::User,
    ];
}

/// Every mapping, by layer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GamepadMappings {
    layers: [Vec<Mapping>; 3],
}
impl app::prelude::Resource for GamepadMappings {}

impl GamepadMappings {
    /// Replace `layer`'s mappings.
    pub fn set(&mut self, layer: MappingLayer, mappings: Vec<Mapping>) {
        self.layers[layer as usize] = mappings;
    }

    pub fn layer(&self, layer: MappingLayer) -> &[Mapping] {
        &self.layers[layer as usize]
    }

    /// The mapping for a pad of `guid`: from the highest layer with one,
    /// and in it the closest GUID ([`Guid::candidates`]), then the last
    /// written, as a later SDL mapping replaces an earlier one.
    pub fn find(&self, guid: Guid) -> Option<(&Mapping, MappingLayer)> {
        let candidates = guid.candidates();
        MappingLayer::ALL.iter().rev().find_map(|&layer| {
            let mappings = self.layer(layer);
            candidates.iter().find_map(|c| {
                mappings
                    .iter()
                    .rev()
                    .find(|m| m.guid == *c && m.crc.is_none_or(|crc| crc == guid.crc()))
                    .map(|m| (m, layer))
            })
        })
    }

    /// The database and environment's, logged.
    pub(crate) fn load() -> Self {
        let mut mappings = GamepadMappings::default();
        let mut database = read(DATABASE);
        if let Ok(path) = std::env::var("SDL_GAMECONTROLLERCONFIG_FILE") {
            database.extend(read(&path));
        }
        mappings.set(MappingLayer::Database, database);
        if let Ok(text) = std::env::var("SDL_GAMECONTROLLERCONFIG") {
            mappings.set(
                MappingLayer::Environment,
                parsed("SDL_GAMECONTROLLERCONFIG", &text),
            );
        }
        mappings
    }
}

fn read(path: &str) -> Vec<Mapping> {
    match std::fs::read_to_string(path) {
        Ok(text) => parsed(path, &text),
        Err(error) => {
            tracing::debug!(path, %error, "input-devices: no gamepad mappings");
            Vec::new()
        }
    }
}

fn parsed(from: &str, text: &str) -> Vec<Mapping> {
    let (mappings, errors) = parse_mappings(text);
    for (line, error) in &errors {
        tracing::warn!(from, line, %error, "input-devices: gamepad mapping skipped");
    }
    tracing::info!(
        from,
        count = mappings.len(),
        "input-devices: gamepad mappings"
    );
    mappings
}

#[cfg(test)]
mod tests {
    use super::super::mapping::tests::XBOX_360;
    use super::*;

    fn mapping(line: &str) -> Mapping {
        Mapping::parse(line).unwrap().unwrap()
    }

    fn pad() -> Guid {
        Guid::evdev(0x03, 0x045e, 0x028e, 0x0110, "Microsoft X-Box 360 pad")
    }

    #[test]
    fn a_database_mapping_without_the_crc_finds_the_pad() {
        let mut all = GamepadMappings::default();
        all.set(MappingLayer::Database, vec![mapping(XBOX_360)]);
        let (found, layer) = all.find(pad()).unwrap();
        assert_eq!(found.name, "Xbox 360 Controller");
        assert_eq!(layer, MappingLayer::Database);
    }

    #[test]
    fn the_user_layer_wins() {
        let mut all = GamepadMappings::default();
        all.set(MappingLayer::Database, vec![mapping(XBOX_360)]);
        let mine = XBOX_360.replace("Xbox 360 Controller", "Mine");
        all.set(MappingLayer::User, vec![mapping(&mine)]);
        assert_eq!(all.find(pad()).unwrap().0.name, "Mine");
        assert_eq!(all.find(pad()).unwrap().1, MappingLayer::User);
    }

    #[test]
    fn in_a_layer_the_closest_guid_then_the_last_wins() {
        let exact = format!("{},Exact,a:b0", pad());
        let later = XBOX_360.replace("Xbox 360 Controller", "Later");
        let mut all = GamepadMappings::default();
        all.set(
            MappingLayer::Database,
            vec![mapping(&exact), mapping(XBOX_360), mapping(&later)],
        );
        assert_eq!(all.find(pad()).unwrap().0.name, "Exact");
        all.set(
            MappingLayer::Database,
            vec![mapping(XBOX_360), mapping(&later)],
        );
        assert_eq!(all.find(pad()).unwrap().0.name, "Later");
    }

    #[test]
    fn another_version_is_found_once_nothing_closer_is() {
        let other = Guid::evdev(0x03, 0x045e, 0x028e, 0x0114, "Microsoft X-Box 360 pad");
        let mut all = GamepadMappings::default();
        let versionless = "030000005e0400008e02000000000000,Any version,a:b0";
        all.set(MappingLayer::Database, vec![mapping(versionless)]);
        assert_eq!(all.find(other).unwrap().0.name, "Any version");
    }

    /// The vendored database reads whole, and maps this host's pad.
    #[test]
    fn the_vendored_database_parses() {
        let text = include_str!("../../resources/gamecontrollerdb/gamecontrollerdb.txt");
        let (mappings, errors) = parse_mappings(text);
        assert!(errors.is_empty(), "{errors:?}");
        assert!(mappings.len() > 500, "{} Linux mappings", mappings.len());
        let mut all = GamepadMappings::default();
        all.set(MappingLayer::Database, mappings);
        assert!(all.find(pad()).is_some());
    }

    #[test]
    fn a_crc_pin_must_match() {
        let pinned = format!("{XBOX_360}crc:{:04x},", pad().crc());
        let wrong = format!("{XBOX_360}crc:{:04x},", pad().crc() ^ 1);
        let mut all = GamepadMappings::default();
        all.set(MappingLayer::Database, vec![mapping(&wrong)]);
        assert!(all.find(pad()).is_none());
        all.set(MappingLayer::Database, vec![mapping(&pinned)]);
        assert!(all.find(pad()).is_some());
    }
}
