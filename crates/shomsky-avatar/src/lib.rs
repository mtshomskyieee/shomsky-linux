//! Terminal avatars for Shomsky Linux.
//!
//! * [`art`] / [`color`]: the half-block text format and xterm-256 colour
//!   science. These are image-free; `engram-shell` links only this half
//!   (`default-features = false`).
//! * [`convert`] (feature `convert`): image → art (subject cutout or card),
//!   fidelity scoring, and cutout confidence. Used by `tools/img2ascii` for
//!   the built-in presets (ADR-0015) and by the `shomsky-avatar` executable
//!   for user imports (ADR-0018).
//! * [`store`]: the on-disk layout for imported avatars (image-free).

pub mod art;
pub mod color;
#[cfg(feature = "convert")]
pub mod convert;
pub mod store;

/// Default avatar size in cells (48×44 pixels).
pub const COLS: u32 = 48;
pub const ROWS: u32 = 22;
