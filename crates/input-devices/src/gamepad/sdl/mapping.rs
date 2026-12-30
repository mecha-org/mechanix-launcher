//! SDL's gamepad mapping strings, as in its controller database
//! (`gamecontrollerdb.txt`) and `SDL_GAMECONTROLLERCONFIG`:
//!
//! ```text
//! 030000005e0400008e02000010010000,Xbox 360 Controller,a:b0,b:b1,dpup:h0.1,lefttrigger:a2,leftx:a0,platform:Linux,
//! ```
//!
//! A GUID, a name, then `output:input` pairs. Inputs are SDL's indices on
//! the device: `b3` its fourth button, `a2` its third axis (`+a2`, `-a2`
//! one half; `a2~` inverted), `h0.4` its first hat pressed down (1 up,
//! 2 right, 4 down, 8 left). Outputs are a standard pad's: `a` `b` `x`
//! `y`, `back` `guide` `start`, the shoulders, sticks, triggers, D-pad,
//! `misc1`, the paddles and `touchpad`.
//!
//! A mapping for another `platform:` is skipped; `crc:` pins the name's
//! CRC; other fields (`hint:`, `sdk>=:`) and outputs this crate doesn't
//! know are passed over, as SDL does.

use std::fmt;

use super::guid::Guid;
use crate::types::{Axis, Button};

/// One pad's mapping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Mapping {
    pub guid: Guid,
    pub name: String,
    /// `crc:`: only a device whose name has this CRC.
    pub crc: Option<u16>,
    pub bindings: Vec<Binding>,
}

/// One `output:input`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Binding {
    pub input: Input,
    pub output: Output,
}

/// An SDL index on the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Input {
    Button(usize),
    Axis {
        index: usize,
        half: Half,
        invert: bool,
    },
    Hat {
        index: usize,
        mask: u8,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Half {
    Full,
    Positive,
    Negative,
}

/// What a binding drives on the standard pad.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Output {
    Button(Button),
    /// An axis, or a half of a stick's (`+leftx`). A trigger is its
    /// button too, pressed past halfway.
    Axis(Axis, Half),
}

/// Why a mapping didn't parse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum MappingError {
    Guid(String),
    NoName,
    /// A field that isn't `key:value`, or an input that isn't `bN`, `aN`
    /// or `hN.M`.
    Field(String),
}

impl fmt::Display for MappingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MappingError::Guid(g) => write!(f, "not a GUID: {g:?}"),
            MappingError::NoName => write!(f, "no name"),
            MappingError::Field(s) => write!(f, "bad field: {s:?}"),
        }
    }
}

impl std::error::Error for MappingError {}

impl Mapping {
    /// One mapping. `None` for another platform's, and for SDL's
    /// `xinput` and `default` mappings, which stand in for no GUID: SDL
    /// takes them for pads its own drivers find, never an evdev one (here
    /// the kernel's layout is the default).
    pub fn parse(line: &str) -> Result<Option<Mapping>, MappingError> {
        let line = line.trim();
        let other_platform = line
            .split(',')
            .filter_map(|f| f.trim().strip_prefix("platform:"))
            .any(|p| p != "Linux");
        let mut fields = line.split(',');
        let guid = fields.next().unwrap_or_default().trim();
        if other_platform
            || guid.eq_ignore_ascii_case("xinput")
            || guid.eq_ignore_ascii_case("default")
        {
            return Ok(None);
        }
        let guid = Guid::parse(guid).ok_or_else(|| MappingError::Guid(guid.into()))?;
        let name = fields.next().ok_or(MappingError::NoName)?.trim().to_owned();
        let mut mapping = Mapping {
            guid,
            name,
            crc: None,
            bindings: Vec::new(),
        };
        for field in fields.map(str::trim).filter(|f| !f.is_empty()) {
            let (key, value) = field
                .split_once(':')
                .ok_or_else(|| MappingError::Field(field.into()))?;
            match key {
                "platform" => {}
                "crc" => {
                    let crc = u16::from_str_radix(value, 16)
                        .map_err(|_| MappingError::Field(field.into()))?;
                    mapping.crc = Some(crc);
                }
                _ => {
                    let Some(output) = output(key) else { continue };
                    let input = input(value).ok_or_else(|| MappingError::Field(field.into()))?;
                    mapping.bindings.push(Binding { input, output });
                }
            }
        }
        Ok(Some(mapping))
    }
}

/// Every mapping in `text`, a line each (blank lines and `#` comments
/// skipped), with what failed by its line number from 1.
pub(super) fn parse_mappings(text: &str) -> (Vec<Mapping>, Vec<(usize, MappingError)>) {
    let mut mappings = Vec::new();
    let mut errors = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        match Mapping::parse(line) {
            Ok(Some(m)) => mappings.push(m),
            Ok(None) => {}
            Err(e) => errors.push((n + 1, e)),
        }
    }
    (mappings, errors)
}

fn output(key: &str) -> Option<Output> {
    use Button as B;
    let button = |b| Some(Output::Button(b));
    match key {
        "a" => button(B::South),
        "b" => button(B::East),
        "x" => button(B::West),
        "y" => button(B::North),
        "back" => button(B::Select),
        "guide" => button(B::Guide),
        "start" => button(B::Start),
        "leftstick" => button(B::LeftStick),
        "rightstick" => button(B::RightStick),
        "leftshoulder" => button(B::LeftShoulder),
        "rightshoulder" => button(B::RightShoulder),
        "dpup" => button(B::DPadUp),
        "dpdown" => button(B::DPadDown),
        "dpleft" => button(B::DPadLeft),
        "dpright" => button(B::DPadRight),
        "misc1" => button(B::Misc1),
        "paddle1" => button(B::Paddle1),
        "paddle2" => button(B::Paddle2),
        "paddle3" => button(B::Paddle3),
        "paddle4" => button(B::Paddle4),
        "touchpad" => button(B::Touchpad),
        "lefttrigger" => Some(Output::Axis(Axis::LeftTrigger, Half::Full)),
        "righttrigger" => Some(Output::Axis(Axis::RightTrigger, Half::Full)),
        _ => {
            let (half, name) = match key.as_bytes().first()? {
                b'+' => (Half::Positive, &key[1..]),
                b'-' => (Half::Negative, &key[1..]),
                _ => (Half::Full, key),
            };
            let axis = match name {
                "leftx" => Axis::LeftX,
                "lefty" => Axis::LeftY,
                "rightx" => Axis::RightX,
                "righty" => Axis::RightY,
                _ => return None,
            };
            Some(Output::Axis(axis, half))
        }
    }
}

fn input(value: &str) -> Option<Input> {
    let index = |s: &str| s.parse::<usize>().ok();
    if let Some(n) = value.strip_prefix('b') {
        return Some(Input::Button(index(n)?));
    }
    if let Some(hat) = value.strip_prefix('h') {
        let (index, mask) = hat.split_once('.')?;
        return Some(Input::Hat {
            index: index.parse().ok()?,
            mask: mask.parse().ok()?,
        });
    }
    let (half, rest) = match value.as_bytes().first()? {
        b'+' => (Half::Positive, &value[1..]),
        b'-' => (Half::Negative, &value[1..]),
        _ => (Half::Full, value),
    };
    let (rest, invert) = match rest.strip_suffix('~') {
        Some(rest) => (rest, true),
        None => (rest, false),
    };
    Some(Input::Axis {
        index: index(rest.strip_prefix('a')?)?,
        half,
        invert,
    })
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// SDL's database line for the Xbox 360 pad.
    pub(crate) const XBOX_360: &str = "030000005e0400008e02000010010000,Xbox 360 Controller,a:b0,b:b1,back:b6,dpdown:h0.4,dpleft:h0.8,dpright:h0.2,dpup:h0.1,guide:b8,leftshoulder:b4,leftstick:b9,lefttrigger:a2,leftx:a0,lefty:a1,rightshoulder:b5,rightstick:b10,righttrigger:a5,rightx:a3,righty:a4,start:b7,x:b2,y:b3,platform:Linux,";

    fn binding(m: &Mapping, output: Output) -> Option<Input> {
        m.bindings
            .iter()
            .find(|b| b.output == output)
            .map(|b| b.input)
    }

    #[test]
    fn a_database_line_parses() {
        let m = Mapping::parse(XBOX_360).unwrap().unwrap();
        assert_eq!(m.guid.to_string(), "030000005e0400008e02000010010000");
        assert_eq!(m.name, "Xbox 360 Controller");
        assert_eq!(m.bindings.len(), 21);
        assert_eq!(
            binding(&m, Output::Button(Button::Guide)),
            Some(Input::Button(8))
        );
        assert_eq!(
            binding(&m, Output::Button(Button::DPadLeft)),
            Some(Input::Hat { index: 0, mask: 8 })
        );
        assert_eq!(
            binding(&m, Output::Axis(Axis::LeftTrigger, Half::Full)),
            Some(Input::Axis {
                index: 2,
                half: Half::Full,
                invert: false
            })
        );
    }

    #[test]
    fn halves_and_inversion() {
        let m = Mapping::parse(
            "03000000000000000000000000000000,Odd,dpleft:-a6,dpright:+a6,righttrigger:a5~,+leftx:b3,crc:1a2b",
        )
        .unwrap()
        .unwrap();
        assert_eq!(m.crc, Some(0x1a2b));
        assert_eq!(
            binding(&m, Output::Button(Button::DPadLeft)),
            Some(Input::Axis {
                index: 6,
                half: Half::Negative,
                invert: false
            })
        );
        assert_eq!(
            binding(&m, Output::Axis(Axis::RightTrigger, Half::Full)),
            Some(Input::Axis {
                index: 5,
                half: Half::Full,
                invert: true
            })
        );
        assert_eq!(
            binding(&m, Output::Axis(Axis::LeftX, Half::Positive)),
            Some(Input::Button(3))
        );
    }

    #[test]
    fn another_platforms_line_is_skipped() {
        let windows = XBOX_360.replace("platform:Linux", "platform:Windows");
        assert_eq!(Mapping::parse(&windows), Ok(None));
    }

    #[test]
    fn sdls_stand_in_mappings_are_skipped() {
        let xinput = XBOX_360.replace("030000005e0400008e02000010010000", "xinput");
        assert_eq!(Mapping::parse(&xinput), Ok(None));
        let default = XBOX_360.replace("030000005e0400008e02000010010000", "default");
        assert_eq!(Mapping::parse(&default), Ok(None));
        // Another platform's line is skipped before its GUID is read.
        assert_eq!(
            Mapping::parse("whatever,Pad,a:b0,platform:Windows,"),
            Ok(None)
        );
    }

    #[test]
    fn unknown_fields_and_outputs_are_passed_over() {
        let m = Mapping::parse(
            "030000005e0400008e02000010010000,Pad,a:b0,hint:!SDL_GAMECONTROLLER_USE_BUTTON_LABELS:=1,misc9:b4,sdk>=:33",
        )
        .unwrap()
        .unwrap();
        assert_eq!(m.bindings.len(), 1);
    }

    #[test]
    fn bad_lines_say_why() {
        assert!(matches!(
            Mapping::parse("nope,Pad,a:b0"),
            Err(MappingError::Guid(_))
        ));
        assert_eq!(
            Mapping::parse("030000005e0400008e02000010010000"),
            Err(MappingError::NoName)
        );
        assert!(matches!(
            Mapping::parse("030000005e0400008e02000010010000,Pad,a:q0"),
            Err(MappingError::Field(_))
        ));
    }

    #[test]
    fn a_file_parses_line_by_line() {
        let text = format!(
            "# SDL's database\n\n{XBOX_360}\nbroken line\n{}\n",
            XBOX_360.replace("platform:Linux", "platform:Mac OS X")
        );
        let (mappings, errors) = parse_mappings(&text);
        assert_eq!(mappings.len(), 1);
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].0, 4);
    }
}
