//! # safemosaic
//!
//! Anti-depix mosaic engine for screenshot tools.
//!
//! The [`MosaicMode::AntiDepixText`] pipeline intentionally destroys the original masked
//! pixels before pixelation:
//!
//! 1. Expand the mask by [`MosaicConfig::padding`] and reconstruct the background strictly
//!    from pixels outside the expanded mask (zero retention of original interior pixels).
//! 2. Generate meaningless CSPRNG text in a coarse style that matches only the local
//!    background/ink colors and a jittered font-size bucket.
//! 3. Apply classic block mosaic averaged strictly over masked pixels, so boundary blocks
//!    never blend unmasked original text into the masked area.
//!
//! The crate has no image-codec, font-file, OCR or OpenCV dependencies: only `rand` and
//! `rand_chacha` for CSPRNG output.

mod background;
mod config;
mod error;
mod glyph;
mod image;
mod mosaic;
#[cfg(test)]
mod tests;

pub use config::{Charset, MosaicConfig, MosaicMode};
pub use error::MosaicError;
pub use glyph::{draw_text, measure_text};
pub use image::{Mask, Point, Rect, RgbaImageMut};
pub use mosaic::{apply_brush, apply_mask, apply_rect, replace_mask_only, replace_rect_only};
