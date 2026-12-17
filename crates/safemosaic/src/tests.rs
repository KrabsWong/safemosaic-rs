use rand::SeedableRng;
use rand_chacha::ChaCha20Rng;

use crate::background;
use crate::config::{Charset, MosaicConfig, MosaicMode};
use crate::error::MosaicError;
use crate::glyph::{draw_text_clipped, measure_text};
use crate::image::{Mask, Point, Rect, RgbaImageMut};
use crate::mosaic::{apply_brush, apply_mask, apply_rect, replace_mask_only, replace_rect_only};

fn solid_image(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
    let mut data = vec![0_u8; width as usize * height as usize * 4];
    for pixel in data.as_chunks_mut::<4>().0 {
        *pixel = color;
    }
    data
}

fn fill_rect_raw(data: &mut [u8], width: usize, rect: Rect, color: [u8; 4]) {
    let x0 = rect.x as usize;
    let y0 = rect.y as usize;
    let x1 = (rect.x + rect.width) as usize;
    let y1 = (rect.y + rect.height) as usize;
    for y in y0..y1 {
        for x in x0..x1 {
            let index = (y * width + x) * 4;
            data[index..index + 4].copy_from_slice(&color);
        }
    }
}

/// Draw blocky fake "text" strokes inside `rect` on a light background.
fn text_like_image(width: u32, height: u32, rect: Rect) -> Vec<u8> {
    let mut data = solid_image(width, height, [244, 246, 249, 255]);
    let text_color = [28, 32, 40, 255];
    let mut x = rect.x;
    while x + 4 <= rect.right() {
        let bar_width = 2 + (x as usize % 3) as u32;
        let top = rect.y + 2 + (x as usize % 4) as u32;
        let bottom = rect.bottom().saturating_sub(2 + (x as usize % 3) as u32);
        if bottom > top {
            fill_rect_raw(
                &mut data,
                width as usize,
                Rect::new(x, top, bar_width.min(rect.right() - x), bottom - top),
                text_color,
            );
        }
        x += 7;
    }
    data
}

fn seeded_config(seed: u8) -> MosaicConfig {
    MosaicConfig {
        session_seed: Some([seed; 32]),
        ..MosaicConfig::default()
    }
}

fn assert_region_eq(before: &[u8], after: &[u8], width: usize, x: usize, y: usize) {
    let index = (y * width + x) * 4;
    assert_eq!(
        &after[index..index + 4],
        &before[index..index + 4],
        "pixel ({x}, {y}) changed unexpectedly"
    );
}

#[test]
fn rgba_image_validates_dimensions_and_buffer() {
    let mut empty: Vec<u8> = Vec::new();
    assert!(matches!(
        RgbaImageMut::new(&mut empty, 0, 2),
        Err(MosaicError::InvalidDimensions { .. })
    ));
    assert!(matches!(
        RgbaImageMut::new(&mut empty, 2, 0),
        Err(MosaicError::InvalidDimensions { .. })
    ));

    let mut short = vec![0_u8; 15];
    assert!(matches!(
        RgbaImageMut::new(&mut short, 2, 2),
        Err(MosaicError::BufferSizeMismatch {
            expected: 16,
            actual: 15
        })
    ));

    let mut data = vec![0_u8; 16];
    let mut view = RgbaImageMut::new(&mut data, 2, 2).expect("valid buffer");
    assert_eq!(view.pixel_count(), 4);
    assert!(view.set_pixel(1, 1, [1, 2, 3, 4]));
    assert_eq!(view.pixel(1, 1), Some([1, 2, 3, 4]));
    assert!(!view.set_pixel(2, 1, [0; 4]));
    assert_eq!(view.pixel(2, 1), None);
}

#[test]
fn mask_from_rect_clips_to_image_and_reports_bounding_box() {
    let mask = Mask::from_rect(10, 10, Rect::new(8, 8, 5, 5));
    assert_eq!(mask.width(), 10);
    assert_eq!(mask.height(), 10);
    assert_eq!(mask.active_count(), 4);
    assert_eq!(mask.bounding_box(), Some(Rect::new(8, 8, 2, 2)));
    assert!(mask.is_active(9, 9));
    assert!(!mask.is_active(7, 7));
    assert!(!mask.is_active(10, 9));

    let empty = Mask::from_rect(10, 10, Rect::new(20, 20, 4, 4));
    assert_eq!(empty.bounding_box(), None);
    assert_eq!(empty.active_count(), 0);

    let zero_area = Mask::from_rect(10, 10, Rect::new(2, 2, 0, 5));
    assert_eq!(zero_area.bounding_box(), None);

    let clipped = Mask::from_rect(10, 10, Rect::new(0, 0, u32::MAX, u32::MAX));
    assert_eq!(clipped.bounding_box(), Some(Rect::new(0, 0, 10, 10)));
    assert_eq!(clipped.active_count(), 100);
}

#[test]
fn mask_from_raw_normalizes_nonzero_and_resizes() {
    let mask = Mask::from_raw(2, 2, vec![0, 1, 200, 0, 255]);
    assert_eq!(mask.data(), &[0, 255, 255, 0]);
    assert_eq!(mask.bounding_box(), Some(Rect::new(0, 0, 2, 2)));

    let short = Mask::from_raw(2, 2, vec![7, 0, 9]);
    assert_eq!(short.data(), &[255, 0, 255, 0]);
}

#[test]
fn mask_dilation_grows_square_and_clamps_at_edges() {
    let base = Mask::from_rect(12, 12, Rect::new(5, 5, 2, 2));
    let grown = base.dilate(2);
    assert_eq!(grown.bounding_box(), Some(Rect::new(3, 3, 6, 6)));
    assert_eq!(grown.active_count(), 36);
    assert!(grown.is_active(3, 3));
    assert!(!grown.is_active(2, 3));
    assert!(base.dilate(0) == base);

    let all = Mask::from_rect(12, 12, Rect::new(0, 0, 1, 1)).dilate(100);
    assert_eq!(all.active_count(), 144);

    let corner = Mask::from_rect(12, 12, Rect::new(0, 0, 1, 1)).dilate(2);
    assert_eq!(corner.bounding_box(), Some(Rect::new(0, 0, 3, 3)));

    let empty = Mask::from_raw(4, 4, vec![0; 16]).dilate(3);
    assert_eq!(empty.bounding_box(), None);
}

#[test]
fn brush_mask_draws_round_dots_and_connected_capsules() {
    let dot = Mask::from_brush_strokes(40, 30, &[Point::new(10.0, 15.0)], 4.0);
    assert!(dot.is_active(10, 15));
    assert!(dot.is_active(13, 15));
    assert!(!dot.is_active(16, 15));
    assert!(dot.active_count() > 30);

    let line =
        Mask::from_brush_strokes(40, 30, &[Point::new(5.0, 5.0), Point::new(35.0, 5.0)], 3.0);
    assert!(line.is_active(20, 5));
    assert!(line.is_active(20, 7));
    assert!(!line.is_active(20, 10));
    assert!(line.is_active(5, 5));
    assert!(line.is_active(35, 5));

    let polyline = Mask::from_brush_strokes(
        40,
        40,
        &[
            Point::new(5.0, 5.0),
            Point::new(15.0, 5.0),
            Point::new(15.0, 15.0),
        ],
        2.5,
    );
    assert!(polyline.is_active(15, 10));
    assert!(polyline.is_active(10, 5));
    assert!(!polyline.is_active(25, 25));

    let empty = Mask::from_brush_strokes(20, 20, &[], 10.0);
    assert_eq!(empty.bounding_box(), None);
    let zero_radius = Mask::from_brush_strokes(20, 20, &[Point::new(10.0, 10.0)], 0.0);
    assert_eq!(zero_radius.bounding_box(), None);
    let non_finite = Mask::from_brush_strokes(
        20,
        20,
        &[Point::new(f32::NAN, 1.0), Point::new(2.0, 2.0)],
        3.0,
    );
    assert!(non_finite.is_active(2, 2));
}

#[test]
fn config_defaults_and_validation_cover_documented_ranges() {
    let config = MosaicConfig::default();
    assert_eq!(config.block_size, 12);
    assert_eq!(config.mode, MosaicMode::AntiDepixText);
    assert_eq!(config.charset, Charset::Mixed);
    assert_eq!(config.padding, 2);
    assert!((config.density - 1.0).abs() < 1.0e-6);
    assert!(config.session_seed.is_none());
    assert!(config.validate().is_ok());

    let too_small = MosaicConfig {
        block_size: 1,
        ..MosaicConfig::default()
    };
    assert_eq!(too_small.validate(), Err(MosaicError::InvalidBlockSize(1)));

    for density in [0.29_f32, 2.01, f32::NAN, f32::INFINITY] {
        let bad = MosaicConfig {
            density,
            ..MosaicConfig::default()
        };
        assert!(matches!(
            bad.validate(),
            Err(MosaicError::InvalidDensity(_))
        ));
    }

    for density in [0.3_f32, 1.0, 2.0] {
        let good = MosaicConfig {
            density,
            ..MosaicConfig::default()
        };
        assert!(good.validate().is_ok());
    }

    let mut data = solid_image(32, 24, [240, 240, 240, 255]);
    let mut img = RgbaImageMut::new(&mut data, 32, 24).expect("valid image");
    assert!(matches!(
        apply_rect(&mut img, Rect::new(4, 4, 10, 10), &too_small),
        Err(MosaicError::InvalidBlockSize(1))
    ));
}

#[test]
fn mismatched_mask_is_rejected_and_out_of_bounds_rect_is_noop() {
    let original = solid_image(20, 16, [230, 232, 236, 255]);
    let mut data = original.clone();
    let mut img = RgbaImageMut::new(&mut data, 20, 16).expect("valid image");
    let wrong_mask = Mask::from_rect(10, 10, Rect::new(1, 1, 4, 4));
    assert!(matches!(
        apply_mask(&mut img, &wrong_mask, &MosaicConfig::default()),
        Err(MosaicError::MaskDimensionMismatch { .. })
    ));
    assert!(apply_rect(&mut img, Rect::new(50, 50, 5, 5), &seeded_config(9)).is_ok());
    assert_eq!(img.data, original.as_slice());
}

#[test]
fn anti_depix_never_modifies_pixels_outside_expanded_mask() {
    let width = 80;
    let height = 48;
    let rect = Rect::new(24, 14, 32, 20);
    let original = text_like_image(width, height, rect);
    let mut data = original.clone();
    let mut img = RgbaImageMut::new(&mut data, width, height).expect("valid image");
    let config = MosaicConfig {
        padding: 2,
        ..seeded_config(3)
    };
    apply_rect(&mut img, rect, &config).expect("render succeeds");

    let mut changed_inside = 0usize;
    for y in 0..height as usize {
        for x in 0..width as usize {
            let inside_expanded = (22..=57).contains(&x) && (12..=35).contains(&y);
            let index = (y * width as usize + x) * 4;
            if inside_expanded {
                if data[index..index + 4] != original[index..index + 4] {
                    changed_inside += 1;
                }
            } else {
                assert_eq!(
                    &data[index..index + 4],
                    &original[index..index + 4],
                    "unmasked pixel ({x}, {y}) changed"
                );
            }
        }
    }
    assert!(changed_inside > 100, "expected masked pixels to change");
}

#[test]
fn background_reconstruction_retains_zero_original_interior_pixels() {
    let width = 40;
    let height = 30;
    let bg = [245_u8, 245, 245, 255];
    let mut data = solid_image(width, height, bg);
    let secret = Rect::new(10, 10, 20, 10);
    fill_rect_raw(&mut data, width as usize, secret, [12, 180, 33, 255]);
    fill_rect_raw(
        &mut data,
        width as usize,
        Rect::new(14, 12, 6, 6),
        [250, 0, 220, 255],
    );
    let original = data.clone();
    let base_mask = Mask::from_rect(width, height, secret);
    let expanded = base_mask.dilate(2);
    let mut rng = ChaCha20Rng::from_seed([7_u8; 32]);

    {
        let mut img = RgbaImageMut::new(&mut data, width, height).expect("valid image");
        let estimate =
            background::replace_background_and_estimate(&mut img, &base_mask, &expanded, &mut rng);
        assert!(estimate.font_height >= 9.0);
        assert_ne!(estimate.ink, [12, 180, 33]);
    }

    // Every reconstructed pixel must be pure outer-boundary background, regardless of the
    // colorful secret that was inside the mask.
    for y in 0..height as usize {
        for x in 0..width as usize {
            let index = (y * width as usize + x) * 4;
            if expanded.is_active(x as u32, y as u32) {
                assert_eq!(
                    &data[index..index + 4],
                    &bg,
                    "reconstructed pixel ({x}, {y}) was not boundary-only"
                );
                if base_mask.is_active(x as u32, y as u32) {
                    assert_ne!(&data[index..index + 4], &original[index..index + 4]);
                }
            } else {
                assert_eq!(&data[index..index + 4], &original[index..index + 4]);
            }
        }
    }
}

#[test]
fn replace_only_erases_secret_and_renders_lighter_gibberish() {
    let width = 120;
    let height = 50;
    let rect = Rect::new(20, 12, 80, 26);
    let mut original = solid_image(width, height, [246, 247, 250, 255]);
    // Solid black secret: far denser than the sparse replacement strokes.
    fill_rect_raw(&mut original, width as usize, rect, [0, 0, 0, 255]);
    let mut data = original.clone();
    let mut img = RgbaImageMut::new(&mut data, width, height).expect("valid image");
    replace_rect_only(&mut img, rect, &seeded_config(11)).expect("replace succeeds");

    let mut dark_before = 0usize;
    let mut dark_after = 0usize;
    let mut light_after = 0usize;
    for y in rect.y..rect.bottom() {
        for x in rect.x..rect.right() {
            let index = (y as usize * width as usize + x as usize) * 4;
            let before_luma = u32::from(original[index])
                + u32::from(original[index + 1])
                + u32::from(original[index + 2]);
            let after_luma =
                u32::from(data[index]) + u32::from(data[index + 1]) + u32::from(data[index + 2]);
            if before_luma < 150 {
                dark_before += 1;
            }
            if after_luma < 150 {
                dark_after += 1;
            }
            if after_luma > 650 {
                light_after += 1;
            }
            assert_eq!(data[index + 3], 255);
        }
    }
    let area = (rect.width * rect.height) as usize;
    assert_eq!(dark_before, area);
    assert!(dark_after > 30, "expected visible replacement strokes");
    assert!(
        dark_after * 2 < area,
        "replacement strokes should be far sparser than the solid secret"
    );
    assert!(light_after > area / 3, "background should be restored");
}

#[test]
fn session_seed_is_deterministic_and_fresh_seeds_vary() {
    let width = 96;
    let height = 40;
    let rect = Rect::new(10, 8, 70, 24);
    let original = text_like_image(width, height, rect);

    let mut a = original.clone();
    let mut b = original.clone();
    let mut c = original.clone();
    {
        let mut img_a = RgbaImageMut::new(&mut a, width, height).expect("valid image");
        replace_rect_only(&mut img_a, rect, &seeded_config(5)).expect("replace succeeds");
    }
    {
        let mut img_b = RgbaImageMut::new(&mut b, width, height).expect("valid image");
        replace_rect_only(&mut img_b, rect, &seeded_config(5)).expect("replace succeeds");
    }
    {
        let mut img_c = RgbaImageMut::new(&mut c, width, height).expect("valid image");
        replace_rect_only(&mut img_c, rect, &seeded_config(6)).expect("replace succeeds");
    }
    assert_eq!(a, b, "same session seed must be deterministic");
    assert_ne!(a, c, "different session seeds must produce different text");

    let config = MosaicConfig {
        padding: 0,
        ..MosaicConfig::default()
    };
    let mut first = original.clone();
    let mut second = original.clone();
    {
        let mut img = RgbaImageMut::new(&mut first, width, height).expect("valid image");
        apply_rect(&mut img, rect, &config).expect("apply succeeds");
    }
    {
        let mut img = RgbaImageMut::new(&mut second, width, height).expect("valid image");
        apply_rect(&mut img, rect, &config).expect("apply succeeds");
    }
    assert_ne!(
        first, second,
        "unseeded calls should use a fresh CSPRNG seed each time"
    );
}

#[test]
fn anti_depix_blocks_average_only_active_pixels_in_replaced_image() {
    for (rect, padding) in [
        (Rect::new(20, 12, 70, 24), 0_u32),
        (Rect::new(13, 9, 53, 23), 2_u32),
        (Rect::new(5, 4, 80, 30), 3_u32),
    ] {
        let width = 96;
        let height = 44;
        let block_size = 7_u32;
        let original = text_like_image(width, height, Rect::new(8, 8, 80, 28));
        let config = MosaicConfig {
            block_size,
            padding,
            ..seeded_config(21)
        };

        let mut replaced = original.clone();
        {
            let mut img = RgbaImageMut::new(&mut replaced, width, height).expect("valid image");
            replace_rect_only(&mut img, rect, &config).expect("replace succeeds");
        }
        let mut applied = original.clone();
        {
            let mut img = RgbaImageMut::new(&mut applied, width, height).expect("valid image");
            apply_rect(&mut img, rect, &config).expect("apply succeeds");
        }

        let expanded = Mask::from_rect(width, height, rect).dilate(padding);
        let bbox = expanded.bounding_box().expect("non-empty mask");
        let block = block_size as usize;
        let start_x = (bbox.x as usize / block) * block;
        let start_y = (bbox.y as usize / block) * block;
        let end_x = (bbox.x + bbox.width) as usize;
        let end_y = (bbox.y + bbox.height) as usize;
        let mut by = start_y;
        while by < end_y {
            let y_end = (by + block).min(height as usize);
            let mut bx = start_x;
            while bx < end_x {
                let x_end = (bx + block).min(width as usize);
                let mut sums = [0_u64; 4];
                let mut count = 0_u64;
                for y in by..y_end {
                    for x in bx..x_end {
                        if expanded.is_active(x as u32, y as u32) {
                            let index = (y * width as usize + x) * 4;
                            for channel in 0..4 {
                                sums[channel] += u64::from(replaced[index + channel]);
                            }
                            count += 1;
                        }
                    }
                }
                if count > 0 {
                    let mut expected = [0_u8; 4];
                    let divisor = count.max(1);
                    for channel in 0..4 {
                        expected[channel] = ((sums[channel] + divisor / 2) / divisor) as u8;
                    }
                    for y in by..y_end {
                        for x in bx..x_end {
                            let index = (y * width as usize + x) * 4;
                            if expanded.is_active(x as u32, y as u32) {
                                assert_eq!(
                                    &applied[index..index + 4],
                                    &expected,
                                    "block pixel ({x}, {y}) mismatch for padding {padding}"
                                );
                            } else {
                                assert_region_eq(&original, &applied, width as usize, x, y);
                            }
                        }
                    }
                } else {
                    for y in by..y_end {
                        for x in bx..x_end {
                            if !expanded.is_active(x as u32, y as u32) {
                                assert_region_eq(&original, &applied, width as usize, x, y);
                            }
                        }
                    }
                }
                bx += block;
            }
            by += block;
        }
    }
}

#[test]
fn traditional_mode_keeps_unmasked_pixels_and_differs_from_anti_depix() {
    let width = 96;
    let height = 44;
    let rect = Rect::new(14, 10, 68, 24);
    let original = text_like_image(width, height, rect);

    let traditional_config = MosaicConfig {
        mode: MosaicMode::Traditional,
        padding: 1,
        block_size: 8,
        ..seeded_config(17)
    };
    let anti_config = MosaicConfig {
        mode: MosaicMode::AntiDepixText,
        padding: 1,
        block_size: 8,
        ..seeded_config(17)
    };

    let mut traditional = original.clone();
    {
        let mut img = RgbaImageMut::new(&mut traditional, width, height).expect("valid image");
        apply_rect(&mut img, rect, &traditional_config).expect("apply succeeds");
    }
    let mut anti = original.clone();
    {
        let mut img = RgbaImageMut::new(&mut anti, width, height).expect("valid image");
        apply_rect(&mut img, rect, &anti_config).expect("apply succeeds");
    }

    let expanded = Mask::from_rect(width, height, rect).dilate(1);
    for y in 0..height as usize {
        for x in 0..width as usize {
            if !expanded.is_active(x as u32, y as u32) {
                assert_region_eq(&original, &traditional, width as usize, x, y);
                assert_region_eq(&original, &anti, width as usize, x, y);
            }
        }
    }
    assert_ne!(traditional, original);
    assert_ne!(anti, original);
    assert_ne!(traditional, anti);

    // Traditional blocks contain exactly the average of the original expanded-mask pixels.
    let block = 8_usize;
    let bx = (rect.x as usize / block) * block;
    let by = (rect.y as usize / block) * block;
    let mut sums = [0_u64; 4];
    let mut count = 0_u64;
    for y in by..(by + block).min(height as usize) {
        for x in bx..(bx + block).min(width as usize) {
            if expanded.is_active(x as u32, y as u32) {
                let index = (y * width as usize + x) * 4;
                for channel in 0..4 {
                    sums[channel] += u64::from(original[index + channel]);
                }
                count += 1;
            }
        }
    }
    assert!(count > 0);
    let expected: Vec<u8> = sums
        .iter()
        .map(|&sum| ((sum + count / 2) / count) as u8)
        .collect();
    for y in by..(by + block).min(height as usize) {
        for x in bx..(bx + block).min(width as usize) {
            if expanded.is_active(x as u32, y as u32) {
                let index = (y * width as usize + x) * 4;
                assert_eq!(&traditional[index..index + 4], expected.as_slice());
            }
        }
    }
}

#[test]
fn padding_covers_border_leakage_area_but_never_goes_beyond_it() {
    let width = 100;
    let height = 60;
    let secret = Rect::new(28, 18, 36, 22);
    let original = text_like_image(width, height, secret);
    let mut data = original.clone();
    let mut img = RgbaImageMut::new(&mut data, width, height).expect("valid image");
    let config = MosaicConfig {
        padding: 3,
        block_size: 6,
        ..seeded_config(31)
    };
    apply_rect(&mut img, secret, &config).expect("apply succeeds");

    let expanded = Mask::from_rect(width, height, secret).dilate(3);
    let mut changed_in_padding = 0usize;
    for y in 0..height as usize {
        for x in 0..width as usize {
            let index = (y * width as usize + x) * 4;
            let in_secret = x >= secret.x as usize
                && x < (secret.x + secret.width) as usize
                && y >= secret.y as usize
                && y < (secret.y + secret.height) as usize;
            if !expanded.is_active(x as u32, y as u32) {
                assert_eq!(
                    &data[index..index + 4],
                    &original[index..index + 4],
                    "pixel ({x}, {y}) outside expanded mask changed"
                );
            } else if !in_secret && data[index..index + 4] != original[index..index + 4] {
                changed_in_padding += 1;
            }
        }
    }
    assert!(
        changed_in_padding > 0,
        "padding ring should participate in erase/replacement"
    );
}

#[test]
fn charsets_and_density_produce_valid_distinct_outputs() {
    let width = 140;
    let height = 44;
    let rect = Rect::new(12, 8, 116, 28);
    let original = text_like_image(width, height, rect);
    let mut outputs = Vec::new();
    for charset in [
        Charset::Mixed,
        Charset::Ascii,
        Charset::Cjk,
        Charset::Digits,
    ] {
        let mut data = original.clone();
        let config = MosaicConfig {
            charset,
            ..seeded_config(13)
        };
        {
            let mut img = RgbaImageMut::new(&mut data, width, height).expect("valid image");
            replace_rect_only(&mut img, rect, &config).expect("replace succeeds");
        }
        let mut changed = 0usize;
        for y in 0..height as usize {
            for x in 0..width as usize {
                let index = (y * width as usize + x) * 4;
                if data[index..index + 4] != original[index..index + 4] {
                    changed += 1;
                }
            }
        }
        assert!(
            changed > 100,
            "charset {charset:?} produced too little text"
        );
        outputs.push(data);
    }
    for i in 0..outputs.len() {
        for j in (i + 1)..outputs.len() {
            assert_ne!(outputs[i], outputs[j], "charsets {i} and {j} should differ");
        }
    }

    let mut sparse = original.clone();
    {
        let mut img = RgbaImageMut::new(&mut sparse, width, height).expect("valid image");
        let config = MosaicConfig {
            density: 0.4,
            ..seeded_config(13)
        };
        replace_rect_only(&mut img, rect, &config).expect("replace succeeds");
    }
    let mut dense = original.clone();
    {
        let mut img = RgbaImageMut::new(&mut dense, width, height).expect("valid image");
        let config = MosaicConfig {
            density: 1.9,
            ..seeded_config(13)
        };
        replace_rect_only(&mut img, rect, &config).expect("replace succeeds");
    }
    assert_ne!(sparse, dense, "density must affect the rendered text");
}

#[test]
fn flat_regions_choose_contrasting_ink_for_light_and_dark_backgrounds() {
    for (bg, expect_darker) in [
        ([248_u8, 248, 248, 255], true),
        ([18_u8, 20, 26, 255], false),
    ] {
        let width = 120;
        let height = 48;
        let rect = Rect::new(14, 10, 92, 28);
        let mut data = solid_image(width, height, bg);
        let mut img = RgbaImageMut::new(&mut data, width, height).expect("valid image");
        replace_rect_only(&mut img, rect, &seeded_config(4)).expect("replace succeeds");

        let bg_luma =
            0.299 * f32::from(bg[0]) + 0.587 * f32::from(bg[1]) + 0.114 * f32::from(bg[2]);
        let mut contrasting = 0usize;
        for y in rect.y..rect.bottom() {
            for x in rect.x..rect.right() {
                let index = (y as usize * width as usize + x as usize) * 4;
                let luma = 0.299 * f32::from(data[index])
                    + 0.587 * f32::from(data[index + 1])
                    + 0.114 * f32::from(data[index + 2]);
                if (expect_darker && luma + 50.0 < bg_luma)
                    || (!expect_darker && luma > bg_luma + 50.0)
                {
                    contrasting += 1;
                }
            }
        }
        assert!(
            contrasting > 40,
            "expected contrasting fallback ink on bg {bg:?}, found {contrasting} px"
        );
    }
}

#[test]
fn brush_apply_affects_only_capsule_and_rejects_bad_radius() {
    let width = 128;
    let height = 80;
    let mut original = solid_image(width, height, [246, 247, 250, 255]);
    for rect in [Rect::new(22, 32, 76, 14), Rect::new(30, 52, 24, 12)] {
        fill_rect_raw(&mut original, width as usize, rect, [30, 34, 42, 255]);
    }

    let points = [
        Point::new(26.0, 40.0),
        Point::new(96.0, 40.0),
        Point::new(96.0, 42.0),
    ];
    let radius = 9.0_f32;
    let config = MosaicConfig {
        padding: 2,
        block_size: 6,
        ..seeded_config(23)
    };
    let mut data = original.clone();
    {
        let mut img = RgbaImageMut::new(&mut data, width, height).expect("valid image");
        apply_brush(&mut img, &points, radius, &config).expect("brush succeeds");
    }

    let reach = radius + config.padding as f32 + 1.0;
    let mut changed_inside = 0usize;
    for y in 0..height as usize {
        for x in 0..width as usize {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let mut min_distance = f32::MAX;
            for segment in points.windows(2) {
                let dx = segment[1].x - segment[0].x;
                let dy = segment[1].y - segment[0].y;
                let len_sq = dx * dx + dy * dy;
                let t = if len_sq > 1.0e-12 {
                    (((px - segment[0].x) * dx + (py - segment[0].y) * dy) / len_sq).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let cx = segment[0].x + t * dx;
                let cy = segment[0].y + t * dy;
                min_distance = min_distance.min(((px - cx).powi(2) + (py - cy).powi(2)).sqrt());
            }
            let index = (y * width as usize + x) * 4;
            if min_distance > reach {
                assert_eq!(
                    &data[index..index + 4],
                    &original[index..index + 4],
                    "brush leaked to pixel ({x}, {y})"
                );
            } else if data[index..index + 4] != original[index..index + 4] {
                changed_inside += 1;
            }
        }
    }
    assert!(changed_inside > 200, "brush region should change visibly");

    let snapshot = data.clone();
    let mut img = RgbaImageMut::new(&mut data, width, height).expect("valid image");
    for bad_radius in [0.0_f32, -2.0, f32::NAN, f32::INFINITY] {
        assert!(matches!(
            apply_brush(&mut img, &[Point::new(10.0, 10.0)], bad_radius, &config),
            Err(MosaicError::InvalidBrushRadius(_))
        ));
    }
    assert_eq!(img.data, snapshot.as_slice());
}

#[test]
fn empty_masks_brush_points_and_full_image_masks_are_handled() {
    let width = 40;
    let height = 30;
    let original = solid_image(width, height, [230, 234, 240, 255]);
    let mut data = original.clone();
    let mut img = RgbaImageMut::new(&mut data, width, height).expect("valid image");
    let config = seeded_config(8);

    let empty = Mask::from_raw(width, height, vec![0; (width * height) as usize]);
    apply_mask(&mut img, &empty, &config).expect("empty mask is a no-op");
    replace_mask_only(&mut img, &empty, &config).expect("empty mask is a no-op");
    apply_brush(&mut img, &[], 10.0, &config).expect("empty brush is a no-op");
    assert_eq!(img.data, original.as_slice());

    // A mask covering the whole image has no boundary; it must still render and mosaic.
    apply_rect(&mut img, Rect::new(0, 0, width, height), &config).expect("full mask works");
    assert_ne!(img.data, original.as_slice());
    assert!(img
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .all(|pixel| pixel[3] == 255));

    // Every 12x12 block over the full image must be uniform.
    for by in (0..height as usize).step_by(12) {
        for bx in (0..width as usize).step_by(12) {
            let first = (by * width as usize + bx) * 4;
            for y in by..(by + 8).min(height as usize) {
                for x in bx..(bx + 8).min(width as usize) {
                    let index = (y * width as usize + x) * 4;
                    assert_eq!(&img.data[index..index + 4], &img.data[first..first + 4]);
                }
            }
        }
    }
}

#[test]
fn vector_glyph_renderer_respects_clip_and_measures_advances() {
    let width = 64;
    let height = 36;
    let original = solid_image(width, height, [250, 250, 250, 255]);
    let mut data = original.clone();
    let clip = Mask::from_rect(width, height, Rect::new(18, 8, 26, 20));
    {
        let mut img = RgbaImageMut::new(&mut data, width, height).expect("valid image");
        let end_x = draw_text_clipped(
            &mut img,
            Some(&clip),
            4.0,
            10.0,
            "A@#9?",
            18.0,
            [20, 20, 20, 255],
        );
        assert!(end_x > 40.0);
        assert!((measure_text("A@#9?", 18.0) - (end_x - 4.0)).abs() < 1.0e-4);
        assert!(measure_text("AB", 18.0) > measure_text("A", 18.0));
        assert_eq!(measure_text("A", 0.0), 0.0);
        let unchanged_x = draw_text_clipped(
            &mut img,
            Some(&clip),
            4.0,
            10.0,
            "A",
            f32::NAN,
            [20, 20, 20, 255],
        );
        assert!((unchanged_x - 4.0).abs() < 1.0e-6);
    }

    let mut changed_inside = 0usize;
    for y in 0..height as usize {
        for x in 0..width as usize {
            let index = (y * width as usize + x) * 4;
            if clip.is_active(x as u32, y as u32) {
                if data[index..index + 4] != original[index..index + 4] {
                    changed_inside += 1;
                }
            } else {
                assert_eq!(
                    &data[index..index + 4],
                    &original[index..index + 4],
                    "glyph leaked outside clip at ({x}, {y})"
                );
            }
        }
    }
    assert!(changed_inside > 100);
}
