//! Colours shared by every media card.

use mecha_wayland::prelude::*;

/// Square behind the album art. Figma Carbon DT/200 `#232325`.
pub const ART_TILE: ColorRole = ColorRole::SurfaceContainerHigh;
/// Media play/pause circle. Figma surface-variant `#141415` (same as the card), outline
/// `#373739` border, on-surface `#F5F5F5` glyph.
pub const BUTTON: ColorRole = ColorRole::SurfaceContainerLow;
pub const BUTTON_BORDER: ColorRole = ColorRole::Outline;
pub const BUTTON_ICON: ColorRole = ColorRole::OnSurface;
