//! MPRIS media UI pieces shared by the notification shade's media cards and
//! the home screen's media widget.
//!
//! Each piece is size-agnostic: the host passes the sizes and text styles
//! it wants, and arranges the pieces in its own card. The player state
//! itself lives in `services::mpris`.

mod album_art;
mod play_button;
pub mod style;
pub mod time;
mod track_info;

pub use album_art::{ART_RASTER, AlbumArt, AlbumArtBuilder, AlbumArtExt, ArtCache, install};
pub use play_button::{PlayButton, PlayButtonBuilder, PlayButtonExt};
pub use track_info::{LineStyle, TrackInfo, TrackInfoBuilder, TrackInfoExt};
