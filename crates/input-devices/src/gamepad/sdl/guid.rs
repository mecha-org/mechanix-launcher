//! SDL's joystick GUID, which names a pad in a mapping: 16 bytes, written
//! as 32 hex digits.
//!
//! For an evdev device (SDL 2.26 and on, and SDL 3), little-endian 16-bit
//! fields: bus, CRC-16 of the name, vendor, 0, product, 0, version, then
//! the driver's signature and data (0 for evdev). A device without vendor
//! and product ids has the name's first 11 bytes after the CRC instead.

use std::fmt;

/// SDL's GUID for a pad.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Guid(pub [u8; 16]);

impl Guid {
    /// An evdev device's, from its ids and name.
    pub fn evdev(bustype: u16, vendor: u16, product: u16, version: u16, name: &str) -> Self {
        let mut b = [0u8; 16];
        b[0..2].copy_from_slice(&bustype.to_le_bytes());
        b[2..4].copy_from_slice(&crc16(name.as_bytes()).to_le_bytes());
        if vendor != 0 && product != 0 {
            b[4..6].copy_from_slice(&vendor.to_le_bytes());
            b[8..10].copy_from_slice(&product.to_le_bytes());
            b[12..14].copy_from_slice(&version.to_le_bytes());
        } else {
            let name = name.as_bytes();
            let n = name.len().min(11);
            b[4..4 + n].copy_from_slice(&name[..n]);
        }
        Guid(b)
    }

    /// From its 32 hex digits.
    pub fn parse(hex: &str) -> Option<Self> {
        if hex.len() != 32 || !hex.is_ascii() {
            return None;
        }
        let mut b = [0u8; 16];
        for (i, byte) in b.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()?;
        }
        Some(Guid(b))
    }

    /// The name's CRC, 0 for none.
    pub fn crc(&self) -> u16 {
        u16::from_le_bytes([self.0[2], self.0[3]])
    }

    fn with_crc(mut self, crc: u16) -> Self {
        self.0[2..4].copy_from_slice(&crc.to_le_bytes());
        self
    }

    /// Whether it carries vendor, product and version, rather than a name.
    fn has_ids(&self) -> bool {
        self.0[6..8] == [0, 0] && self.0[10..12] == [0, 0] && self.0[4..6] != [0, 0]
    }

    fn without_version(mut self) -> Self {
        if self.has_ids() {
            self.0[12..14].copy_from_slice(&[0, 0]);
        }
        self
    }

    /// The GUIDs a mapping may be written for, best first: exactly this;
    /// without the name's CRC, as most of SDL's database is; then either
    /// without the version, as SDL tries harder.
    pub(super) fn candidates(&self) -> Vec<Guid> {
        let mut all = vec![
            *self,
            self.with_crc(0),
            self.without_version(),
            self.with_crc(0).without_version(),
        ];
        let mut seen = Vec::new();
        all.retain(|g| {
            let new = !seen.contains(g);
            seen.push(*g);
            new
        });
        all
    }
}

impl fmt::Display for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|b| write!(f, "{b:02x}"))
    }
}

/// SDL's `SDL_crc16`: CRC-16/ARC.
pub(super) fn crc16(data: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &byte in data {
        crc ^= u16::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xa001
            } else {
                crc >> 1
            };
        }
    }
    crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc16_is_crc16_arc() {
        assert_eq!(crc16(b"123456789"), 0xbb3d);
        assert_eq!(crc16(b""), 0);
    }

    /// This host's Xbox 360 pad (xpad): its GUID without the CRC is the
    /// one SDL's database has for it.
    #[test]
    fn an_xbox_360_pads_guid() {
        let guid = Guid::evdev(0x03, 0x045e, 0x028e, 0x0110, "Microsoft X-Box 360 pad");
        assert_eq!(guid.crc(), crc16(b"Microsoft X-Box 360 pad"));
        assert_eq!(
            guid.with_crc(0).to_string(),
            "030000005e0400008e02000010010000"
        );
        assert_eq!(Guid::parse(&guid.to_string()), Some(guid));
    }

    #[test]
    fn without_ids_the_name_is_in_it() {
        let guid = Guid::evdev(0x05, 0, 0, 0, "Pad");
        assert_eq!(&guid.0[4..8], b"Pad\0");
        assert!(!guid.has_ids());
        // Nothing to drop but the CRC.
        assert_eq!(guid.candidates(), [guid, guid.with_crc(0)]);
    }

    #[test]
    fn candidates_go_from_exact_to_loose() {
        let guid = Guid::evdev(0x03, 0x045e, 0x028e, 0x0110, "Microsoft X-Box 360 pad");
        let c = guid.candidates();
        assert_eq!(c.len(), 4);
        assert_eq!(c[0], guid);
        assert_eq!(c[1].to_string(), "030000005e0400008e02000010010000");
        assert_eq!(c[3].to_string(), "030000005e0400008e02000000000000");
    }

    #[test]
    fn bad_hex_is_no_guid() {
        assert_eq!(Guid::parse("03"), None);
        assert_eq!(Guid::parse(&"zz".repeat(16)), None);
    }
}
