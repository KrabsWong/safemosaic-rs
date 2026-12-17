//! C ABI for `safemosaic`.
//!
//! All exported functions are `extern "C"`, never unwind across the FFI boundary, validate
//! pointers/arguments defensively and return `SAFEMOSAIC_OK` (0) or a negative error code.

use std::mem::size_of;
use std::panic::{catch_unwind, AssertUnwindSafe};

use safemosaic::{
    apply_brush as core_apply_brush, apply_mask as core_apply_mask, apply_rect as core_apply_rect,
    Charset, Mask, MosaicConfig, MosaicError, MosaicMode, Point, Rect, RgbaImageMut,
};

/// Operation completed successfully.
pub const SAFEMOSAIC_OK: i32 = 0;
/// A required pointer argument was null.
pub const SAFEMOSAIC_ERR_NULL_POINTER: i32 = -1;
/// An argument or configuration value was invalid.
pub const SAFEMOSAIC_ERR_INVALID_ARGUMENT: i32 = -2;
/// A rectangle extended outside the image bounds.
pub const SAFEMOSAIC_ERR_OUT_OF_BOUNDS: i32 = -3;
/// An unexpected internal failure was caught at the FFI boundary.
pub const SAFEMOSAIC_ERR_PROCESSING: i32 = -4;

/// C configuration structure. Must match `SafeMosaicConfig` in `include/safemosaic.h`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SafeMosaicConfig {
    /// Mosaic block side length in pixels (must be >= 2).
    pub block_size: u32,
    /// `0 = AntiDepixText`, `1 = Traditional`.
    pub mode: u32,
    /// `0 = Mixed`, `1 = Ascii`, `2 = Cjk`, `3 = Digits`.
    pub charset: u32,
    /// Pixels added around the selection to prevent border stroke leakage.
    pub padding: u32,
    /// Replacement text density (`0.3..=2.0`).
    pub density: f32,
    /// Nonzero when `session_seed` should be used for deterministic output.
    pub has_session_seed: u8,
    /// Deterministic ChaCha20 seed bytes.
    pub session_seed: [u8; 32],
}

/// C point structure for brush strokes.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SafeMosaicPoint {
    pub x: f32,
    pub y: f32,
}

/// Return the default configuration.
#[no_mangle]
pub extern "C" fn safemosaic_config_default() -> SafeMosaicConfig {
    let defaults = MosaicConfig::default();
    SafeMosaicConfig {
        block_size: defaults.block_size,
        mode: 0,
        charset: 0,
        padding: defaults.padding,
        density: defaults.density,
        has_session_seed: 0,
        session_seed: [0; 32],
    }
}

/// Apply safemosaic to rectangle `(x, y, rect_w, rect_h)` of a tightly packed RGBA8 buffer.
///
/// # Safety
///
/// `rgba` must point to `width * height * 4` writable bytes, and `config` must point to a
/// valid `SafeMosaicConfig` (or be null, which returns `SAFEMOSAIC_ERR_NULL_POINTER`).
#[no_mangle]
pub unsafe extern "C" fn safemosaic_apply_rect(
    rgba: *mut u8,
    width: u32,
    height: u32,
    x: u32,
    y: u32,
    rect_w: u32,
    rect_h: u32,
    config: *const SafeMosaicConfig,
) -> i32 {
    match catch_unwind(AssertUnwindSafe(|| unsafe {
        apply_rect_impl(rgba, width, height, x, y, rect_w, rect_h, config)
    })) {
        Ok(code) => code,
        Err(_) => SAFEMOSAIC_ERR_PROCESSING,
    }
}

/// Apply safemosaic to every pixel whose mask byte is nonzero.
///
/// # Safety
///
/// `rgba` must point to `width * height * 4` writable bytes, `mask` must point to
/// `width * height` readable bytes, and `config` must be a valid pointer or null (which
/// returns `SAFEMOSAIC_ERR_NULL_POINTER`).
#[no_mangle]
pub unsafe extern "C" fn safemosaic_apply_mask(
    rgba: *mut u8,
    width: u32,
    height: u32,
    mask: *const u8,
    config: *const SafeMosaicConfig,
) -> i32 {
    match catch_unwind(AssertUnwindSafe(|| unsafe {
        apply_mask_impl(rgba, width, height, mask, config)
    })) {
        Ok(code) => code,
        Err(_) => SAFEMOSAIC_ERR_PROCESSING,
    }
}

/// Apply safemosaic along a brush polyline made of connected capsule strokes.
///
/// # Safety
///
/// `rgba` must point to `width * height * 4` writable bytes, `points` must point to
/// `point_count` readable `SafeMosaicPoint` values (with `point_count > 0`), and `config`
/// must be a valid pointer or null (which returns `SAFEMOSAIC_ERR_NULL_POINTER`).
#[no_mangle]
pub unsafe extern "C" fn safemosaic_apply_brush(
    rgba: *mut u8,
    width: u32,
    height: u32,
    points: *const SafeMosaicPoint,
    point_count: usize,
    radius: f32,
    config: *const SafeMosaicConfig,
) -> i32 {
    match catch_unwind(AssertUnwindSafe(|| unsafe {
        apply_brush_impl(rgba, width, height, points, point_count, radius, config)
    })) {
        Ok(code) => code,
        Err(_) => SAFEMOSAIC_ERR_PROCESSING,
    }
}

fn map_core_error(_error: MosaicError) -> i32 {
    SAFEMOSAIC_ERR_INVALID_ARGUMENT
}

/// # Safety
/// `rgba` must be null or valid for `width * height * 4` writable bytes for the returned view.
unsafe fn rgba_mut<'a>(rgba: *mut u8, width: u32, height: u32) -> Result<RgbaImageMut<'a>, i32> {
    if rgba.is_null() {
        return Err(SAFEMOSAIC_ERR_NULL_POINTER);
    }
    let len = checked_rgba_len(width, height)?;
    let slice = unsafe { std::slice::from_raw_parts_mut(rgba, len) };
    RgbaImageMut::new(slice, width, height).map_err(map_core_error)
}

fn checked_rgba_len(width: u32, height: u32) -> Result<usize, i32> {
    if width == 0 || height == 0 {
        return Err(SAFEMOSAIC_ERR_INVALID_ARGUMENT);
    }
    let pixels = (width as usize)
        .checked_mul(height as usize)
        .ok_or(SAFEMOSAIC_ERR_INVALID_ARGUMENT)?;
    pixels.checked_mul(4).ok_or(SAFEMOSAIC_ERR_INVALID_ARGUMENT)
}

/// # Safety
/// `config` must be null or point to a valid, properly aligned `SafeMosaicConfig`.
unsafe fn read_config(config: *const SafeMosaicConfig) -> Result<MosaicConfig, i32> {
    if config.is_null() {
        return Err(SAFEMOSAIC_ERR_NULL_POINTER);
    }
    let raw = unsafe { *config };
    let mode = match raw.mode {
        0 => MosaicMode::AntiDepixText,
        1 => MosaicMode::Traditional,
        _ => return Err(SAFEMOSAIC_ERR_INVALID_ARGUMENT),
    };
    let charset = match raw.charset {
        0 => Charset::Mixed,
        1 => Charset::Ascii,
        2 => Charset::Cjk,
        3 => Charset::Digits,
        _ => return Err(SAFEMOSAIC_ERR_INVALID_ARGUMENT),
    };
    let config = MosaicConfig {
        block_size: raw.block_size,
        mode,
        charset,
        padding: raw.padding,
        density: raw.density,
        session_seed: if raw.has_session_seed != 0 {
            Some(raw.session_seed)
        } else {
            None
        },
    };
    config.validate().map_err(map_core_error)?;
    Ok(config)
}

/// # Safety
/// Pointer arguments follow the contract documented on `safemosaic_apply_rect`.
#[allow(clippy::too_many_arguments)]
unsafe fn apply_rect_impl(
    rgba: *mut u8,
    width: u32,
    height: u32,
    x: u32,
    y: u32,
    rect_w: u32,
    rect_h: u32,
    config: *const SafeMosaicConfig,
) -> i32 {
    if rgba.is_null() || config.is_null() {
        return SAFEMOSAIC_ERR_NULL_POINTER;
    }
    let config = match unsafe { read_config(config) } {
        Ok(value) => value,
        Err(code) => return code,
    };
    if let Err(code) = checked_rgba_len(width, height) {
        return code;
    }
    if rect_w == 0 || rect_h == 0 {
        return SAFEMOSAIC_ERR_INVALID_ARGUMENT;
    }
    let Some(x_end) = x.checked_add(rect_w) else {
        return SAFEMOSAIC_ERR_OUT_OF_BOUNDS;
    };
    let Some(y_end) = y.checked_add(rect_h) else {
        return SAFEMOSAIC_ERR_OUT_OF_BOUNDS;
    };
    if x_end > width || y_end > height {
        return SAFEMOSAIC_ERR_OUT_OF_BOUNDS;
    }
    let mut img = match unsafe { rgba_mut(rgba, width, height) } {
        Ok(value) => value,
        Err(code) => return code,
    };
    match core_apply_rect(&mut img, Rect::new(x, y, rect_w, rect_h), &config) {
        Ok(()) => SAFEMOSAIC_OK,
        Err(error) => map_core_error(error),
    }
}

/// # Safety
/// Pointer arguments follow the contract documented on `safemosaic_apply_mask`.
unsafe fn apply_mask_impl(
    rgba: *mut u8,
    width: u32,
    height: u32,
    mask: *const u8,
    config: *const SafeMosaicConfig,
) -> i32 {
    if rgba.is_null() || mask.is_null() || config.is_null() {
        return SAFEMOSAIC_ERR_NULL_POINTER;
    }
    let config = match unsafe { read_config(config) } {
        Ok(value) => value,
        Err(code) => return code,
    };
    if width == 0 || height == 0 {
        return SAFEMOSAIC_ERR_INVALID_ARGUMENT;
    }
    let Some(pixel_count) = (width as usize).checked_mul(height as usize) else {
        return SAFEMOSAIC_ERR_INVALID_ARGUMENT;
    };
    let mask_bytes = unsafe { std::slice::from_raw_parts(mask, pixel_count) };
    let mask = Mask::from_raw(width, height, mask_bytes.to_vec());
    let mut img = match unsafe { rgba_mut(rgba, width, height) } {
        Ok(value) => value,
        Err(code) => return code,
    };
    match core_apply_mask(&mut img, &mask, &config) {
        Ok(()) => SAFEMOSAIC_OK,
        Err(error) => map_core_error(error),
    }
}

/// # Safety
/// Pointer arguments follow the contract documented on `safemosaic_apply_brush`.
unsafe fn apply_brush_impl(
    rgba: *mut u8,
    width: u32,
    height: u32,
    points: *const SafeMosaicPoint,
    point_count: usize,
    radius: f32,
    config: *const SafeMosaicConfig,
) -> i32 {
    if rgba.is_null() || points.is_null() || config.is_null() {
        return SAFEMOSAIC_ERR_NULL_POINTER;
    }
    let config = match unsafe { read_config(config) } {
        Ok(value) => value,
        Err(code) => return code,
    };
    if point_count == 0
        || point_count > isize::MAX as usize / size_of::<SafeMosaicPoint>()
        || !radius.is_finite()
        || radius <= 0.0
    {
        return SAFEMOSAIC_ERR_INVALID_ARGUMENT;
    }
    let raw_points = unsafe { std::slice::from_raw_parts(points, point_count) };
    let mut converted = Vec::with_capacity(point_count);
    for point in raw_points {
        if !point.x.is_finite() || !point.y.is_finite() {
            return SAFEMOSAIC_ERR_INVALID_ARGUMENT;
        }
        converted.push(Point::new(point.x, point.y));
    }
    let mut img = match unsafe { rgba_mut(rgba, width, height) } {
        Ok(value) => value,
        Err(code) => return code,
    };
    match core_apply_brush(&mut img, &converted, radius, &config) {
        Ok(()) => SAFEMOSAIC_OK,
        Err(error) => map_core_error(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid_rgba(width: u32, height: u32) -> Vec<u8> {
        let mut data = vec![0_u8; (width * height * 4) as usize];
        for pixel in data.as_chunks_mut::<4>().0 {
            *pixel = [245, 246, 248, 255];
        }
        data
    }

    fn fill_region(
        data: &mut [u8],
        width: usize,
        x: usize,
        y: usize,
        w: usize,
        h: usize,
        color: [u8; 4],
    ) {
        for py in y..y + h {
            for px in x..x + w {
                let index = (py * width + px) * 4;
                data[index..index + 4].copy_from_slice(&color);
            }
        }
    }

    #[test]
    fn default_config_matches_core_defaults() {
        let config = safemosaic_config_default();
        assert_eq!(config.block_size, 12);
        assert_eq!(config.mode, 0);
        assert_eq!(config.charset, 0);
        assert_eq!(config.padding, 2);
        assert!((config.density - 1.0).abs() < 1.0e-6);
        assert_eq!(config.has_session_seed, 0);
        assert_eq!(config.session_seed, [0_u8; 32]);
    }

    #[test]
    fn null_and_invalid_arguments_return_error_codes() {
        let mut data = solid_rgba(16, 16);
        let config = safemosaic_config_default();
        unsafe {
            assert_eq!(
                safemosaic_apply_rect(std::ptr::null_mut(), 16, 16, 0, 0, 8, 8, &config),
                SAFEMOSAIC_ERR_NULL_POINTER
            );
            assert_eq!(
                safemosaic_apply_rect(data.as_mut_ptr(), 16, 16, 0, 0, 8, 8, std::ptr::null()),
                SAFEMOSAIC_ERR_NULL_POINTER
            );
            assert_eq!(
                safemosaic_apply_rect(data.as_mut_ptr(), 0, 16, 0, 0, 8, 8, &config),
                SAFEMOSAIC_ERR_INVALID_ARGUMENT
            );
            assert_eq!(
                safemosaic_apply_rect(data.as_mut_ptr(), 16, 16, 10, 10, 8, 8, &config),
                SAFEMOSAIC_ERR_OUT_OF_BOUNDS
            );
            assert_eq!(
                safemosaic_apply_rect(data.as_mut_ptr(), 16, 16, 0, 0, 0, 8, &config),
                SAFEMOSAIC_ERR_INVALID_ARGUMENT
            );
            assert_eq!(
                safemosaic_apply_mask(data.as_mut_ptr(), 16, 16, std::ptr::null(), &config),
                SAFEMOSAIC_ERR_NULL_POINTER
            );
            assert_eq!(
                safemosaic_apply_brush(
                    data.as_mut_ptr(),
                    16,
                    16,
                    std::ptr::null(),
                    0,
                    4.0,
                    &config
                ),
                SAFEMOSAIC_ERR_NULL_POINTER
            );

            let point = SafeMosaicPoint { x: 4.0, y: 4.0 };
            assert_eq!(
                safemosaic_apply_brush(data.as_mut_ptr(), 16, 16, &point, 0, 4.0, &config),
                SAFEMOSAIC_ERR_INVALID_ARGUMENT
            );
            assert_eq!(
                safemosaic_apply_brush(data.as_mut_ptr(), 16, 16, &point, 1, 0.0, &config),
                SAFEMOSAIC_ERR_INVALID_ARGUMENT
            );
            let bad_point = SafeMosaicPoint {
                x: f32::NAN,
                y: 4.0,
            };
            assert_eq!(
                safemosaic_apply_brush(data.as_mut_ptr(), 16, 16, &bad_point, 1, 4.0, &config),
                SAFEMOSAIC_ERR_INVALID_ARGUMENT
            );
        }
    }

    #[test]
    fn invalid_config_values_are_rejected() {
        let mut data = solid_rgba(24, 24);
        unsafe {
            let mut config = safemosaic_config_default();
            config.mode = 2;
            assert_eq!(
                safemosaic_apply_rect(data.as_mut_ptr(), 24, 24, 2, 2, 10, 10, &config),
                SAFEMOSAIC_ERR_INVALID_ARGUMENT
            );

            let mut config = safemosaic_config_default();
            config.charset = 4;
            assert_eq!(
                safemosaic_apply_rect(data.as_mut_ptr(), 24, 24, 2, 2, 10, 10, &config),
                SAFEMOSAIC_ERR_INVALID_ARGUMENT
            );

            let mut config = safemosaic_config_default();
            config.block_size = 1;
            assert_eq!(
                safemosaic_apply_rect(data.as_mut_ptr(), 24, 24, 2, 2, 10, 10, &config),
                SAFEMOSAIC_ERR_INVALID_ARGUMENT
            );

            let mut config = safemosaic_config_default();
            config.density = 5.0;
            assert_eq!(
                safemosaic_apply_rect(data.as_mut_ptr(), 24, 24, 2, 2, 10, 10, &config),
                SAFEMOSAIC_ERR_INVALID_ARGUMENT
            );
        }
    }

    #[test]
    fn rect_mask_and_brush_paths_work_through_the_c_abi() {
        let width = 96_u32;
        let height = 64_u32;
        let mut original = solid_rgba(width, height);
        fill_region(
            &mut original,
            width as usize,
            12,
            12,
            50,
            14,
            [20, 24, 32, 255],
        );
        fill_region(
            &mut original,
            width as usize,
            12,
            40,
            40,
            12,
            [20, 24, 32, 255],
        );

        let mut config = safemosaic_config_default();
        config.session_seed = [42; 32];
        config.has_session_seed = 1;

        // Rectangle path.
        let mut data = original.clone();
        unsafe {
            let rc =
                safemosaic_apply_rect(data.as_mut_ptr(), width, height, 10, 10, 56, 20, &config);
            assert_eq!(rc, SAFEMOSAIC_OK);
        }
        for (index, (&before, &after)) in original.iter().zip(data.iter()).enumerate() {
            let pixel = index / 4;
            let x = pixel % width as usize;
            let y = pixel / width as usize;
            if !(8..=67).contains(&x) || !(8..=31).contains(&y) {
                assert_eq!(before, after, "rect leaked at ({x}, {y})");
            }
        }
        assert_ne!(data, original);

        // Mask path: mask only the top-left 4x4 pixel block.
        let mut mask = vec![0_u8; (width * height) as usize];
        for y in 4..8 {
            for x in 4..8 {
                mask[y as usize * width as usize + x as usize] = 1;
            }
        }
        let mut masked = original.clone();
        unsafe {
            let rc =
                safemosaic_apply_mask(masked.as_mut_ptr(), width, height, mask.as_ptr(), &config);
            assert_eq!(rc, SAFEMOSAIC_OK);
        }
        let mut mask_changed = false;
        for y in 0..height as usize {
            for x in 0..width as usize {
                let index = (y * width as usize + x) * 4;
                let inside_mask = (4..8).contains(&x) && (4..8).contains(&y);
                // padding = 2 expands the 4..8 mask to the 2..10 area.
                let inside_padded = (2..10).contains(&x) && (2..10).contains(&y);
                if inside_mask {
                    if masked[index..index + 4] != original[index..index + 4] {
                        mask_changed = true;
                    }
                } else if !inside_padded {
                    assert_eq!(
                        &masked[index..index + 4],
                        &original[index..index + 4],
                        "mask leaked at ({x}, {y})"
                    );
                }
            }
        }
        assert!(mask_changed);

        // Brush path.
        let points = [
            SafeMosaicPoint { x: 16.0, y: 46.0 },
            SafeMosaicPoint { x: 46.0, y: 46.0 },
        ];
        let mut brushed = original.clone();
        unsafe {
            let rc = safemosaic_apply_brush(
                brushed.as_mut_ptr(),
                width,
                height,
                points.as_ptr(),
                points.len(),
                6.0,
                &config,
            );
            assert_eq!(rc, SAFEMOSAIC_OK);
        }
        assert_ne!(brushed, original);
        let far_index = (60 * width as usize + 90) * 4;
        assert_eq!(
            &brushed[far_index..far_index + 4],
            &original[far_index..far_index + 4]
        );
    }
}
