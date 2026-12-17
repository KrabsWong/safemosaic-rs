use rand::rngs::OsRng;
use rand::{RngCore, SeedableRng};
use rand_chacha::ChaCha20Rng;

use crate::background;
use crate::config::{MosaicConfig, MosaicMode};
use crate::error::MosaicError;
use crate::glyph::{self, GibberishStyle};
use crate::image::{Mask, Point, Rect, RgbaImageMut};

/// Replace the masked region with meaningless CSPRNG text, then apply block mosaic.
///
/// With `MosaicMode::Traditional`, classic block mosaic is applied directly to the masked
/// pixels instead. In both modes the mask is expanded by `config.padding` first, and pixels
/// outside the expanded mask are never modified.
pub fn apply_mask(
    img: &mut RgbaImageMut<'_>,
    mask: &Mask,
    config: &MosaicConfig,
) -> Result<(), MosaicError> {
    config.validate()?;
    validate_mask(img, mask)?;
    let expanded = mask.dilate(config.padding);
    if expanded.bounding_box().is_none() {
        return Ok(());
    }
    match config.mode {
        MosaicMode::AntiDepixText => {
            let mut rng = make_rng(config);
            replace_target(img, mask, &expanded, config, &mut rng);
            apply_block_mosaic(img, &expanded, config.block_size);
        }
        MosaicMode::Traditional => {
            apply_block_mosaic(img, &expanded, config.block_size);
        }
    }
    Ok(())
}

/// Replace the rectangular region with meaningless CSPRNG text, then apply block mosaic.
///
/// The rectangle is clipped to the image bounds. An empty or fully out-of-bounds rectangle is
/// a no-op.
pub fn apply_rect(
    img: &mut RgbaImageMut<'_>,
    rect: Rect,
    config: &MosaicConfig,
) -> Result<(), MosaicError> {
    config.validate()?;
    let mask = Mask::from_rect(img.width, img.height, rect);
    apply_mask(img, &mask, config)
}

/// Replace brush-stroke regions with meaningless CSPRNG text, then apply block mosaic.
///
/// Adjacent points form capsule strokes; a single point forms a round dot. Empty points are
/// a no-op. A non-finite or non-positive radius returns `MosaicError::InvalidBrushRadius`.
pub fn apply_brush(
    img: &mut RgbaImageMut<'_>,
    points: &[Point],
    radius: f32,
    config: &MosaicConfig,
) -> Result<(), MosaicError> {
    config.validate()?;
    validate_brush_radius(radius)?;
    if points.is_empty() {
        return Ok(());
    }
    let mask = Mask::from_brush_strokes(img.width, img.height, points, radius);
    apply_mask(img, &mask, config)
}

/// Run only the background erase and meaningless-text replacement for a rectangle.
///
/// No final pixelation is applied, which makes the synthetic text directly inspectable.
pub fn replace_rect_only(
    img: &mut RgbaImageMut<'_>,
    rect: Rect,
    config: &MosaicConfig,
) -> Result<(), MosaicError> {
    config.validate()?;
    let mask = Mask::from_rect(img.width, img.height, rect);
    replace_mask_only(img, &mask, config)
}

/// Run only the background erase and meaningless-text replacement for a mask.
///
/// No final pixelation is applied.
pub fn replace_mask_only(
    img: &mut RgbaImageMut<'_>,
    mask: &Mask,
    config: &MosaicConfig,
) -> Result<(), MosaicError> {
    config.validate()?;
    validate_mask(img, mask)?;
    let expanded = mask.dilate(config.padding);
    if expanded.bounding_box().is_none() {
        return Ok(());
    }
    let mut rng = make_rng(config);
    replace_target(img, mask, &expanded, config, &mut rng);
    Ok(())
}

fn validate_mask(img: &RgbaImageMut<'_>, mask: &Mask) -> Result<(), MosaicError> {
    if mask.width() != img.width || mask.height() != img.height {
        return Err(MosaicError::MaskDimensionMismatch {
            image_width: img.width,
            image_height: img.height,
            mask_width: mask.width(),
            mask_height: mask.height(),
        });
    }
    Ok(())
}

fn validate_brush_radius(radius: f32) -> Result<(), MosaicError> {
    if !radius.is_finite() || radius <= 0.0 {
        return Err(MosaicError::InvalidBrushRadius(radius));
    }
    Ok(())
}

/// Build a fresh CSPRNG. With a session seed this is deterministic ChaCha20; otherwise the
/// ChaCha20 key is filled from the operating system CSPRNG on every call.
fn make_rng(config: &MosaicConfig) -> ChaCha20Rng {
    match config.session_seed {
        Some(seed) => ChaCha20Rng::from_seed(seed),
        None => {
            let mut seed = [0u8; 32];
            OsRng.fill_bytes(&mut seed);
            ChaCha20Rng::from_seed(seed)
        }
    }
}

fn replace_target(
    img: &mut RgbaImageMut<'_>,
    base_mask: &Mask,
    expanded: &Mask,
    config: &MosaicConfig,
    rng: &mut ChaCha20Rng,
) {
    let Some(bbox) = expanded.bounding_box() else {
        return;
    };
    let estimate = background::replace_background_and_estimate(img, base_mask, expanded, rng);
    let style = GibberishStyle {
        charset: config.charset,
        ink: estimate.ink,
        font_height: estimate.font_height,
        density: config.density,
    };
    glyph::render_gibberish(img, bbox, expanded, style, rng);
}

/// Classic block mosaic over active mask pixels only.
///
/// Blocks are aligned to the image pixel grid and cover the active mask's bounding box. Each
/// block's RGBA average is computed strictly over active masked pixels, so unmasked pixels
/// can never bleed into a boundary block.
fn apply_block_mosaic(img: &mut RgbaImageMut<'_>, mask: &Mask, block_size: u32) {
    let Some(bbox) = mask.bounding_box() else {
        return;
    };
    if block_size == 0 {
        return;
    }
    let width = img.width as usize;
    let height = img.height as usize;
    let block = block_size as usize;

    let end_x = (bbox.x as usize + bbox.width as usize).min(width);
    let end_y = (bbox.y as usize + bbox.height as usize).min(height);
    let start_x = (bbox.x as usize / block) * block;
    let start_y = (bbox.y as usize / block) * block;

    let mut block_y = start_y;
    while block_y < end_y {
        let y_end = (block_y + block).min(height);
        let mut block_x = start_x;
        while block_x < end_x {
            let x_end = (block_x + block).min(width);
            let mut sums = [0_u64; 4];
            let mut count = 0_u64;

            let mut y = block_y;
            while y < y_end {
                let row = y * width;
                let mut x = block_x;
                while x < x_end {
                    let mask_index = row + x;
                    if mask.data()[mask_index] != 0 {
                        let index = mask_index * 4;
                        sums[0] += u64::from(img.data[index]);
                        sums[1] += u64::from(img.data[index + 1]);
                        sums[2] += u64::from(img.data[index + 2]);
                        sums[3] += u64::from(img.data[index + 3]);
                        count += 1;
                    }
                    x += 1;
                }
                y += 1;
            }

            if count > 0 {
                let mut average = [0_u8; 4];
                let divisor = count.max(1);
                for channel in 0..4 {
                    average[channel] = ((sums[channel] + divisor / 2) / divisor) as u8;
                }
                let mut y = block_y;
                while y < y_end {
                    let row = y * width;
                    let mut x = block_x;
                    while x < x_end {
                        let mask_index = row + x;
                        if mask.data()[mask_index] != 0 {
                            let index = mask_index * 4;
                            img.data[index..index + 4].copy_from_slice(&average);
                        }
                        x += 1;
                    }
                    y += 1;
                }
            }

            block_x += block;
        }
        block_y += block;
    }
}
