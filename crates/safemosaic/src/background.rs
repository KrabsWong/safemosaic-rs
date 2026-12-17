use rand::Rng;
use rand_chacha::ChaCha20Rng;

use crate::image::{Mask, RgbaImageMut};

const INK_DISTANCE_THRESHOLD: f32 = 60.0;
const RING_WIDTH: i64 = 3;
const FONT_BUCKETS: [f32; 4] = [14.0, 18.0, 22.0, 28.0];
const FALLBACK_BACKGROUND: [u8; 3] = [244, 246, 249];

/// Coarse style information extracted before the original content is erased.
#[derive(Debug, Clone, Copy)]
pub(crate) struct StyleEstimate {
    pub ink: [u8; 3],
    pub font_height: f32,
}

#[derive(Debug, Clone, Copy)]
struct BoundaryInfo {
    rgb: [u8; 3],
}

/// Erase every active pixel of `expanded` using boundary-only reconstruction and estimate
/// coarse ink and font-size parameters from the original unmasked pixels.
///
/// The original interior is used only for coarse color/height statistics; reconstructed
/// background pixels are derived exclusively from the original pixels outside `expanded`.
pub(crate) fn replace_background_and_estimate(
    img: &mut RgbaImageMut<'_>,
    base_mask: &Mask,
    expanded: &Mask,
    rng: &mut ChaCha20Rng,
) -> StyleEstimate {
    let width = img.width as usize;
    let height = img.height as usize;
    let original = img.data.to_vec();

    let ring = collect_outer_ring(width, height, expanded);
    let boundary = if ring.is_empty() {
        BoundaryInfo {
            rgb: FALLBACK_BACKGROUND,
        }
    } else {
        BoundaryInfo {
            rgb: median_color(&original, width, &ring),
        }
    };

    let style = estimate_style(&original, width, base_mask, boundary, rng);
    reconstruct_background(img, &original, expanded, boundary);
    style
}

/// Collect unique pixels in the 1..=3 pixel ring immediately outside the expanded mask.
fn collect_outer_ring(width: usize, height: usize, mask: &Mask) -> Vec<(u32, u32)> {
    let Some(bbox) = mask.bounding_box() else {
        return Vec::new();
    };
    let x0 = (bbox.x as i64 - RING_WIDTH).max(0) as usize;
    let y0 = (bbox.y as i64 - RING_WIDTH).max(0) as usize;
    let x1 = (bbox.right() as i64 + RING_WIDTH).min(width as i64 - 1);
    let y1 = (bbox.bottom() as i64 + RING_WIDTH).min(height as i64 - 1);
    if x1 < x0 as i64 || y1 < y0 as i64 {
        return Vec::new();
    }

    let mut ring = Vec::new();
    let mut y = y0;
    while y <= y1 as usize {
        let mut x = x0;
        while x <= x1 as usize {
            if !mask.is_active(x as u32, y as u32) && has_active_neighbor(mask, x, y) {
                ring.push((x as u32, y as u32));
            }
            x += 1;
        }
        y += 1;
    }
    ring
}

fn has_active_neighbor(mask: &Mask, x: usize, y: usize) -> bool {
    let width = mask.width() as usize;
    let height = mask.height() as usize;
    let nx1 = (x + RING_WIDTH as usize).min(width - 1);
    let ny1 = (y + RING_WIDTH as usize).min(height - 1);
    let mut ny = y.saturating_sub(RING_WIDTH as usize);
    while ny <= ny1 {
        let mut nx = x.saturating_sub(RING_WIDTH as usize);
        while nx <= nx1 {
            if mask.is_active(nx as u32, ny as u32) {
                return true;
            }
            nx += 1;
        }
        ny += 1;
    }
    false
}

/// Per-channel median of ring pixels.
fn median_color(rgba: &[u8], width: usize, pixels: &[(u32, u32)]) -> [u8; 3] {
    let mut channels = [
        Vec::with_capacity(pixels.len()),
        Vec::with_capacity(pixels.len()),
        Vec::with_capacity(pixels.len()),
    ];
    for &(x, y) in pixels {
        let index = (y as usize * width + x as usize) * 4;
        channels[0].push(rgba[index]);
        channels[1].push(rgba[index + 1]);
        channels[2].push(rgba[index + 2]);
    }
    let mut out = [0u8; 3];
    for (channel, values) in channels.iter_mut().enumerate() {
        values.sort_unstable();
        out[channel] = values[values.len() / 2];
    }
    out
}

fn color_distance(a: [u8; 3], b: [u8; 3]) -> f32 {
    let dr = a[0] as f32 - b[0] as f32;
    let dg = a[1] as f32 - b[1] as f32;
    let db = a[2] as f32 - b[2] as f32;
    (dr * dr + dg * dg + db * db).sqrt()
}

fn luminance(rgb: [u8; 3]) -> f32 {
    0.299 * rgb[0] as f32 + 0.587 * rgb[1] as f32 + 0.114 * rgb[2] as f32
}

fn quantize_channel(value: f32) -> i32 {
    ((value.max(0.0) as u32 + 8) / 16 * 16).min(255) as i32
}

fn estimate_style(
    original: &[u8],
    width: usize,
    base_mask: &Mask,
    boundary: BoundaryInfo,
    rng: &mut ChaCha20Rng,
) -> StyleEstimate {
    let bg = boundary.rgb;
    let mut weighted_sum = [0.0_f64; 3];
    let mut weight_total = 0.0_f64;
    let mut foreground_count = 0usize;

    if let Some(bbox) = base_mask.bounding_box() {
        for y in bbox.y..bbox.bottom() {
            for x in bbox.x..bbox.right() {
                if !base_mask.is_active(x, y) {
                    continue;
                }
                let index = (y as usize * width + x as usize) * 4;
                let rgb = [original[index], original[index + 1], original[index + 2]];
                let distance = color_distance(rgb, bg);
                if distance > INK_DISTANCE_THRESHOLD {
                    let weight = f64::from(distance - INK_DISTANCE_THRESHOLD + 1.0);
                    weighted_sum[0] += f64::from(rgb[0]) * weight;
                    weighted_sum[1] += f64::from(rgb[1]) * weight;
                    weighted_sum[2] += f64::from(rgb[2]) * weight;
                    weight_total += weight;
                    foreground_count += 1;
                }
            }
        }
    }

    let fallback_ink = if luminance(bg) >= 128.0 {
        [42.0_f32, 46.0, 54.0]
    } else {
        [220.0_f32, 224.0, 230.0]
    };

    let mut ink = fallback_ink;
    if foreground_count >= 3 && weight_total > 0.0 {
        let candidate = [
            (weighted_sum[0] / weight_total) as f32,
            (weighted_sum[1] / weight_total) as f32,
            (weighted_sum[2] / weight_total) as f32,
        ];
        let candidate_rgb = [
            candidate[0].round().clamp(0.0, 255.0) as u8,
            candidate[1].round().clamp(0.0, 255.0) as u8,
            candidate[2].round().clamp(0.0, 255.0) as u8,
        ];
        if color_distance(candidate_rgb, bg) >= 58.0 {
            ink = candidate;
        }
    }

    // Quantize to a coarse palette and add tiny CSPRNG jitter so exact original color
    // statistics cannot be recovered from the replaced region.
    let mut final_ink = [0u8; 3];
    for channel in 0..3 {
        let base = quantize_channel(ink[channel]);
        let jitter = rng.gen_range(-6..=6_i32);
        final_ink[channel] = (base + jitter).clamp(0, 255) as u8;
    }

    let mask_height = base_mask.bounding_box().map_or(1, |bbox| bbox.height);
    let font_height = estimate_font_height(mask_height, rng);

    StyleEstimate {
        ink: final_ink,
        font_height,
    }
}

/// Pick a coarse font-height bucket loosely bounded by the mask height and jitter it ±15%.
fn estimate_font_height(mask_height: u32, rng: &mut ChaCha20Rng) -> f32 {
    let target = (mask_height as f32 * 0.60).clamp(10.0, 34.0);
    let mut bucket = FONT_BUCKETS[0];
    let mut best_delta = f32::MAX;
    for &candidate in &FONT_BUCKETS {
        let delta = (candidate - target).abs();
        if delta < best_delta {
            best_delta = delta;
            bucket = candidate;
        }
    }
    let jitter = rng.gen_range(-0.15_f32..=0.15_f32);
    (bucket * (1.0 + jitter)).clamp(9.0, 36.0)
}

/// Overwrite every active pixel of `expanded` with a background RGB derived strictly from
/// the nearest original pixels on the outer side of the mask.
fn reconstruct_background(
    img: &mut RgbaImageMut<'_>,
    original: &[u8],
    expanded: &Mask,
    boundary: BoundaryInfo,
) {
    let Some(bbox) = expanded.bounding_box() else {
        return;
    };
    let width = img.width as usize;
    let height = img.height as usize;
    let bx0 = bbox.x as usize;
    let by0 = bbox.y as usize;
    let bw = bbox.width as usize;
    let bh = bbox.height as usize;

    // Precompute nearest inactive pixel above/below for every pixel in the expanded bbox.
    let mut above = vec![-1_i32; bw * bh];
    let mut below = vec![-1_i32; bw * bh];
    for local_x in 0..bw {
        let x = bx0 + local_x;
        let mut last = -1_i32;
        for y in 0..by0 + bh {
            let active = expanded.data()[y * width + x] != 0;
            if !active {
                last = y as i32;
            } else if y >= by0 {
                above[(y - by0) * bw + local_x] = last;
            }
        }
        last = -1;
        for y in (by0..height).rev() {
            let active = expanded.data()[y * width + x] != 0;
            if !active {
                last = y as i32;
            } else if y < by0 + bh {
                below[(y - by0) * bw + local_x] = last;
            }
        }
    }

    let mut row_left = vec![-1_i32; bw];
    let mut row_right = vec![-1_i32; bw];

    for y in by0..by0 + bh {
        // Nearest inactive pixel to the left/right on this row.
        let mut last = -1_i32;
        let row_end = bx0 + bw - 1;
        for x in 0..=row_end {
            if expanded.data()[y * width + x] == 0 {
                last = x as i32;
            }
            if x >= bx0 {
                row_left[x - bx0] = last;
            }
        }
        last = -1;
        for x in (bx0..width).rev() {
            if expanded.data()[y * width + x] == 0 {
                last = x as i32;
            }
            if x <= row_end {
                row_right[x - bx0] = last;
            }
        }

        for local_x in 0..bw {
            let x = bx0 + local_x;
            if expanded.data()[y * width + x] == 0 {
                continue;
            }

            let mut h_sum = [0.0_f32; 3];
            let mut h_weight = 0.0_f32;
            let left = row_left[local_x];
            if left >= 0 {
                let source = (y * width + left as usize) * 4;
                let weight = 1.0 / (x as f32 - left as f32);
                for channel in 0..3 {
                    h_sum[channel] += original[source + channel] as f32 * weight;
                }
                h_weight += weight;
            }
            let right = row_right[local_x];
            if right >= 0 {
                let source = (y * width + right as usize) * 4;
                let weight = 1.0 / (right as f32 - x as f32);
                for channel in 0..3 {
                    h_sum[channel] += original[source + channel] as f32 * weight;
                }
                h_weight += weight;
            }

            let mut v_sum = [0.0_f32; 3];
            let mut v_weight = 0.0_f32;
            let local_index = (y - by0) * bw + local_x;
            let up = above[local_index];
            if up >= 0 {
                let source = (up as usize * width + x) * 4;
                let weight = 1.0 / (y as f32 - up as f32);
                for channel in 0..3 {
                    v_sum[channel] += original[source + channel] as f32 * weight;
                }
                v_weight += weight;
            }
            let down = below[local_index];
            if down >= 0 {
                let source = (down as usize * width + x) * 4;
                let weight = 1.0 / (down as f32 - y as f32);
                for channel in 0..3 {
                    v_sum[channel] += original[source + channel] as f32 * weight;
                }
                v_weight += weight;
            }

            let rgb = if h_weight > 0.0 && v_weight > 0.0 {
                let inv_h = 1.0 / h_weight;
                let inv_v = 1.0 / v_weight;
                [
                    ((h_sum[0] * inv_h + v_sum[0] * inv_v) * 0.5).round(),
                    ((h_sum[1] * inv_h + v_sum[1] * inv_v) * 0.5).round(),
                    ((h_sum[2] * inv_h + v_sum[2] * inv_v) * 0.5).round(),
                ]
            } else if h_weight > 0.0 {
                [
                    (h_sum[0] / h_weight).round(),
                    (h_sum[1] / h_weight).round(),
                    (h_sum[2] / h_weight).round(),
                ]
            } else if v_weight > 0.0 {
                [
                    (v_sum[0] / v_weight).round(),
                    (v_sum[1] / v_weight).round(),
                    (v_sum[2] / v_weight).round(),
                ]
            } else {
                [
                    boundary.rgb[0] as f32,
                    boundary.rgb[1] as f32,
                    boundary.rgb[2] as f32,
                ]
            };

            let target = (y * width + x) * 4;
            img.data[target] = rgb[0].clamp(0.0, 255.0) as u8;
            img.data[target + 1] = rgb[1].clamp(0.0, 255.0) as u8;
            img.data[target + 2] = rgb[2].clamp(0.0, 255.0) as u8;
            img.data[target + 3] = 255;
        }
    }
}
