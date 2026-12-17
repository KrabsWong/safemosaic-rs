use rand::Rng;
use rand_chacha::ChaCha20Rng;

use crate::config::Charset;
use crate::image::{Mask, Rect, RgbaImageMut};

type Polyline = &'static [(f32, f32)];

const UPPERCASE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const LOWERCASE: &[u8] = b"abcdefghijklmnopqrstuvwxyz";
const DIGITS: &[u8] = b"0123456789";
const SYMBOLS: &[u8] = b"-_.:/@#!?+=%&";

/// Style parameters for CSPRNG replacement text rendering.
#[derive(Debug, Clone, Copy)]
pub(crate) struct GibberishStyle {
    pub charset: Charset,
    pub ink: [u8; 3],
    pub font_height: f32,
    pub density: f32,
}

struct DrawParams {
    origin_x: f32,
    origin_y: f32,
    glyph_width: f32,
    glyph_height: f32,
    half_stroke: f32,
    color: [u8; 3],
    alpha: f32,
}

enum GlyphPick {
    Ascii(char),
    Cjk,
}

/// Measure the horizontal advance of `text` for the public vector text renderer.
///
/// ASCII characters use a proportional monospace-style cell; non-ASCII characters use a
/// square CJK-width cell. Spaces are narrower.
pub fn measure_text(text: &str, font_size: f32) -> f32 {
    if !font_size.is_finite() || font_size <= 0.0 {
        return 0.0;
    }
    text.chars().map(|ch| char_advance(ch, font_size)).sum()
}

fn char_advance(ch: char, font_size: f32) -> f32 {
    if ch == ' ' {
        font_size * 0.40
    } else if ch.is_ascii() {
        font_size * 0.66
    } else {
        font_size
    }
}

/// Draw crisp anti-aliased vector text onto an RGBA image and return the ending x position.
///
/// `y` is the top of the glyph cell and `font_size` is the cell height in pixels. ASCII
/// glyphs (letters, digits and punctuation) are supported directly. The alpha byte of
/// `color` controls opacity. Returns `x` unchanged for invalid font sizes.
pub fn draw_text(
    img: &mut RgbaImageMut<'_>,
    x: f32,
    y: f32,
    text: &str,
    font_size: f32,
    color: [u8; 4],
) -> f32 {
    draw_text_clipped(img, None, x, y, text, font_size, color)
}

pub(crate) fn draw_text_clipped(
    img: &mut RgbaImageMut<'_>,
    clip: Option<&Mask>,
    x: f32,
    y: f32,
    text: &str,
    font_size: f32,
    color: [u8; 4],
) -> f32 {
    if !font_size.is_finite() || font_size <= 0.0 || !x.is_finite() || !y.is_finite() {
        return x;
    }

    let stroke_width = (font_size * 0.095).max(1.35);
    let half_stroke = stroke_width * 0.5;
    let alpha = f32::from(color[3]) / 255.0;
    let rgb = [color[0], color[1], color[2]];
    let mut cursor = x;

    for ch in text.chars() {
        if ch == ' ' {
            cursor += char_advance(ch, font_size);
            continue;
        }
        if ch.is_ascii() {
            let cell_width = font_size * 0.66;
            if let Some(polylines) = ascii_glyph(ch) {
                let strokes: Vec<Vec<(f32, f32)>> =
                    polylines.iter().map(|line| line.to_vec()).collect();
                let params = DrawParams {
                    origin_x: cursor,
                    origin_y: y,
                    glyph_width: cell_width,
                    glyph_height: font_size,
                    half_stroke,
                    color: rgb,
                    alpha,
                };
                draw_normalized_strokes(img, &strokes, params, clip);
            }
            cursor += cell_width;
        } else {
            // Public text rendering only defines ASCII strokes; advance a square CJK cell.
            cursor += font_size;
        }
    }
    cursor
}

/// Draw CSPRNG-generated meaningless text across `bbox`, strictly clipped to active pixels
/// of `clip`.
pub(crate) fn render_gibberish(
    img: &mut RgbaImageMut<'_>,
    bbox: Rect,
    clip: &Mask,
    style: GibberishStyle,
    rng: &mut ChaCha20Rng,
) {
    if bbox.is_empty() {
        return;
    }
    let fs = style.font_height.max(1.0);
    let density = style.density.clamp(0.3, 2.0);
    let spacing = (1.0 / density).clamp(0.58, 1.70);
    let base_line_height = fs * rng.gen_range(1.22_f32..1.38_f32);
    let avail_h = bbox.height as f32;
    let line_count: usize = if avail_h >= fs {
        (((avail_h - fs) / base_line_height).floor() as usize) + 1
    } else {
        1
    };

    let total_span = fs + (line_count.saturating_sub(1)) as f32 * base_line_height;
    let leftover = avail_h - total_span;
    let start_y = if leftover > 0.0 {
        let fraction = if line_count == 1 {
            rng.gen_range(0.32_f32..0.68_f32)
        } else {
            rng.gen_range(0.18_f32..0.52_f32)
        };
        bbox.y as f32 + leftover * fraction
    } else {
        bbox.y as f32 + leftover * 0.5
    };
    let bbox_top = bbox.y as f32;
    let bbox_bottom = bbox_top + avail_h;
    let line_right = bbox.x as f32 + bbox.width as f32 + fs * 0.25;

    for line_idx in 0..line_count {
        let line_jitter = if line_idx == 0 {
            0.0
        } else {
            rng.gen_range(-0.045_f32..=0.045_f32) * base_line_height
        };
        let mut y = start_y + line_idx as f32 * base_line_height + line_jitter;
        if avail_h >= fs {
            y = y.clamp(bbox_top, bbox_bottom - fs);
        }
        let mut x = bbox.x as f32 - fs * rng.gen_range(0.0_f32..0.35_f32);
        let mut chars_since_space = 0_u32;
        let mut guard = 0_u32;

        while x < line_right && guard < 20_000 {
            guard += 1;
            let base_space_probability = if chars_since_space >= 9 {
                0.72
            } else if chars_since_space >= 3 {
                0.16
            } else {
                0.0
            };
            let space_probability = (base_space_probability / density.sqrt()).min(0.75);
            if rng.gen::<f32>() < space_probability {
                x += fs * rng.gen_range(0.35_f32..0.75_f32);
                chars_since_space = 0;
                continue;
            }

            match pick_glyph(style.charset, rng) {
                GlyphPick::Ascii(ch) => {
                    let cell_width = fs * 0.66;
                    if let Some(polylines) = ascii_glyph(ch) {
                        let strokes: Vec<Vec<(f32, f32)>> =
                            polylines.iter().map(|line| line.to_vec()).collect();
                        let opacity = rng.gen_range(0.84_f32..0.99_f32);
                        let weight = rng.gen_range(0.88_f32..1.12_f32);
                        let stroke_width = (fs * 0.095).max(1.35) * weight;
                        let params = DrawParams {
                            origin_x: x,
                            origin_y: y,
                            glyph_width: cell_width,
                            glyph_height: fs,
                            half_stroke: stroke_width * 0.5,
                            color: style.ink,
                            alpha: opacity,
                        };
                        draw_normalized_strokes(img, &strokes, params, Some(clip));
                    }
                    let advance = cell_width * (1.04 + rng.gen_range(0.0_f32..0.08_f32)) * spacing;
                    x += advance;
                }
                GlyphPick::Cjk => {
                    let strokes = cjk_strokes(rng);
                    let opacity = rng.gen_range(0.84_f32..0.99_f32);
                    let weight = rng.gen_range(0.88_f32..1.12_f32);
                    let stroke_width = (fs * 0.095).max(1.35) * weight;
                    let params = DrawParams {
                        origin_x: x,
                        origin_y: y,
                        glyph_width: fs,
                        glyph_height: fs,
                        half_stroke: stroke_width * 0.5,
                        color: style.ink,
                        alpha: opacity,
                    };
                    draw_normalized_strokes(img, &strokes, params, Some(clip));
                    let advance = fs * (1.04 + rng.gen_range(0.0_f32..0.08_f32)) * spacing;
                    x += advance;
                }
            }
            chars_since_space += 1;
        }
    }
}

fn pick_glyph(charset: Charset, rng: &mut ChaCha20Rng) -> GlyphPick {
    match charset {
        Charset::Cjk => GlyphPick::Cjk,
        Charset::Digits => {
            let index = rng.gen_range(0..DIGITS.len());
            GlyphPick::Ascii(DIGITS[index] as char)
        }
        Charset::Ascii => GlyphPick::Ascii(pick_ascii_char(rng)),
        Charset::Mixed => {
            if rng.gen_range(0..100) < 28 {
                GlyphPick::Cjk
            } else {
                GlyphPick::Ascii(pick_ascii_char(rng))
            }
        }
    }
}

fn pick_ascii_char(rng: &mut ChaCha20Rng) -> char {
    let bucket = rng.gen_range(0..100);
    let pool = match bucket {
        0..=29 => UPPERCASE,
        30..=59 => LOWERCASE,
        60..=82 => DIGITS,
        _ => SYMBOLS,
    };
    let index = rng.gen_range(0..pool.len());
    pool[index] as char
}

fn draw_normalized_strokes(
    img: &mut RgbaImageMut<'_>,
    strokes: &[Vec<(f32, f32)>],
    params: DrawParams,
    clip: Option<&Mask>,
) {
    let width = img.width;
    let height = img.height;
    if width == 0 || height == 0 || strokes.is_empty() {
        return;
    }

    let mut pixel_strokes: Vec<Vec<(f32, f32)>> = Vec::with_capacity(strokes.len());
    let mut min_x = f32::MAX;
    let mut min_y = f32::MAX;
    let mut max_x = f32::MIN;
    let mut max_y = f32::MIN;
    for stroke in strokes {
        if stroke.is_empty() {
            continue;
        }
        let transformed: Vec<(f32, f32)> = stroke
            .iter()
            .map(|&(nx, ny)| {
                (
                    params.origin_x + nx * params.glyph_width,
                    params.origin_y + ny * params.glyph_height,
                )
            })
            .collect();
        for &(px, py) in &transformed {
            min_x = min_x.min(px);
            min_y = min_y.min(py);
            max_x = max_x.max(px);
            max_y = max_y.max(py);
        }
        pixel_strokes.push(transformed);
    }
    if pixel_strokes.is_empty() {
        return;
    }

    let padding = params.half_stroke + 1.0;
    let raw_min_x = min_x - padding;
    let raw_min_y = min_y - padding;
    let raw_max_x = max_x + padding;
    let raw_max_y = max_y + padding;
    if raw_max_x < 0.0 || raw_max_y < 0.0 {
        return;
    }
    let max_pixel_x = width as f32 - 1.0;
    let max_pixel_y = height as f32 - 1.0;
    if raw_min_x > max_pixel_x || raw_min_y > max_pixel_y {
        return;
    }
    let x_start = raw_min_x.max(0.0).min(max_pixel_x) as u32;
    let y_start = raw_min_y.max(0.0).min(max_pixel_y) as u32;
    let x_end = raw_max_x.max(0.0).min(max_pixel_x) as u32;
    let y_end = raw_max_y.max(0.0).min(max_pixel_y) as u32;

    let mut y = y_start;
    while y <= y_end {
        let py = y as f32 + 0.5;
        let mut x = x_start;
        while x <= x_end {
            if let Some(clip_mask) = clip {
                if !clip_mask.is_active(x, y) {
                    x += 1;
                    continue;
                }
            }
            let px = x as f32 + 0.5;
            let coverage = stroke_coverage(px, py, params.half_stroke, &pixel_strokes);
            if coverage > 0.0 {
                let index = ((y as usize * width as usize) + x as usize) * 4;
                blend_pixel(
                    &mut img.data[index..index + 4],
                    params.color,
                    coverage * params.alpha,
                );
            }
            x += 1;
        }
        y += 1;
    }
}

fn stroke_coverage(px: f32, py: f32, half_stroke: f32, strokes: &[Vec<(f32, f32)>]) -> f32 {
    let mut best = 0.0_f32;
    for stroke in strokes {
        if stroke.len() == 1 {
            let dx = px - stroke[0].0;
            let dy = py - stroke[0].1;
            let distance = (dx * dx + dy * dy).sqrt();
            let coverage = smooth_coverage(distance, half_stroke);
            if coverage > best {
                best = coverage;
            }
        }
        for segment in stroke.windows(2) {
            let distance = distance_to_segment(px, py, segment[0], segment[1]);
            let coverage = smooth_coverage(distance, half_stroke);
            if coverage > best {
                best = coverage;
            }
        }
    }
    best
}

fn smooth_coverage(distance: f32, half_stroke: f32) -> f32 {
    let t = (half_stroke + 0.5 - distance).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn distance_to_segment(px: f32, py: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let vx = b.0 - a.0;
    let vy = b.1 - a.1;
    let wx = px - a.0;
    let wy = py - a.1;
    let len_sq = vx * vx + vy * vy;
    let t = if len_sq > 1.0e-12 {
        ((wx * vx + wy * vy) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let dx = px - (a.0 + t * vx);
    let dy = py - (a.1 + t * vy);
    (dx * dx + dy * dy).sqrt()
}

fn blend_pixel(dst: &mut [u8], color: [u8; 3], alpha: f32) {
    let a = alpha.clamp(0.0, 1.0);
    let inv = 1.0 - a;
    dst[0] = (f32::from(dst[0]) * inv + f32::from(color[0]) * a)
        .round()
        .clamp(0.0, 255.0) as u8;
    dst[1] = (f32::from(dst[1]) * inv + f32::from(color[1]) * a)
        .round()
        .clamp(0.0, 255.0) as u8;
    dst[2] = (f32::from(dst[2]) * inv + f32::from(color[2]) * a)
        .round()
        .clamp(0.0, 255.0) as u8;
    dst[3] = 255;
}

// ---------------------------------------------------------------------------
// CJK-like ideograph generator
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
enum ComponentKind {
    Box,
    Cross,
    Horizontals,
    Slants,
    Hook,
    Frame,
    Roof,
    LeftRadical,
}

fn random_component_kind(rng: &mut ChaCha20Rng) -> ComponentKind {
    match rng.gen_range(0..6) {
        0 => ComponentKind::Box,
        1 => ComponentKind::Cross,
        2 => ComponentKind::Horizontals,
        3 => ComponentKind::Slants,
        4 => ComponentKind::Hook,
        _ => ComponentKind::Frame,
    }
}

fn push_local(
    out: &mut Vec<Vec<(f32, f32)>>,
    x0: f32,
    y0: f32,
    w: f32,
    h: f32,
    local: &[(f32, f32)],
) {
    out.push(
        local
            .iter()
            .map(|&(nx, ny)| (x0 + nx * w, y0 + ny * h))
            .collect(),
    );
}

#[allow(clippy::too_many_arguments)]
fn add_component(
    out: &mut Vec<Vec<(f32, f32)>>,
    rng: &mut ChaCha20Rng,
    x0: f32,
    y0: f32,
    w: f32,
    h: f32,
    kind: ComponentKind,
    complexity: u32,
) {
    match kind {
        ComponentKind::Box => {
            let inset = rng.gen_range(0.08_f32..0.16_f32);
            let left = inset;
            let right = 1.0 - inset;
            let top = inset;
            let bottom = 1.0 - inset * 0.8;
            push_local(
                out,
                x0,
                y0,
                w,
                h,
                &[
                    (left, top),
                    (right, top),
                    (right, bottom),
                    (left, bottom),
                    (left, top),
                ],
            );
            if complexity >= 3 {
                let mid_y = rng.gen_range(0.42_f32..0.58_f32);
                push_local(out, x0, y0, w, h, &[(left, mid_y), (right, mid_y)]);
            }
            if complexity >= 4 {
                let mid_x = rng.gen_range(0.42_f32..0.58_f32);
                push_local(out, x0, y0, w, h, &[(mid_x, top), (mid_x, bottom)]);
            }
        }
        ComponentKind::Cross => {
            let cross_y = rng.gen_range(0.38_f32..0.56_f32);
            push_local(out, x0, y0, w, h, &[(0.05, cross_y), (0.95, cross_y)]);
            let cross_x = rng.gen_range(0.42_f32..0.58_f32);
            push_local(out, x0, y0, w, h, &[(cross_x, 0.04), (cross_x, 0.96)]);
            if complexity >= 3 {
                let low_y = rng.gen_range(0.70_f32..0.84_f32);
                let left = rng.gen_range(0.12_f32..0.24_f32);
                let right = rng.gen_range(0.76_f32..0.88_f32);
                push_local(out, x0, y0, w, h, &[(left, low_y), (right, low_y)]);
            }
            if complexity >= 4 {
                push_local(out, x0, y0, w, h, &[(0.16, 0.20), (0.36, 0.12)]);
            }
        }
        ComponentKind::Horizontals => {
            let count = complexity.clamp(2, 4);
            let step = 0.68 / (count - 1).max(1) as f32;
            for i in 0..count {
                let y = 0.16 + i as f32 * step + rng.gen_range(-0.03_f32..0.03_f32);
                let left = rng.gen_range(0.04_f32..0.14_f32);
                let right = rng.gen_range(0.86_f32..0.96_f32);
                push_local(out, x0, y0, w, h, &[(left, y), (right, y)]);
            }
            let vertical_x = rng.gen_range(0.44_f32..0.56_f32);
            push_local(out, x0, y0, w, h, &[(vertical_x, 0.05), (vertical_x, 0.95)]);
        }
        ComponentKind::Slants => {
            let apex_x = rng.gen_range(0.42_f32..0.58_f32);
            push_local(out, x0, y0, w, h, &[(apex_x, 0.06), (0.12, 0.88)]);
            push_local(out, x0, y0, w, h, &[(apex_x, 0.06), (0.88, 0.88)]);
            let bar_y = rng.gen_range(0.38_f32..0.52_f32);
            push_local(out, x0, y0, w, h, &[(0.24, bar_y), (0.78, bar_y)]);
            if complexity >= 4 {
                let stem_x = rng.gen_range(0.45_f32..0.55_f32);
                push_local(out, x0, y0, w, h, &[(stem_x, 0.36), (stem_x, 0.95)]);
            }
        }
        ComponentKind::Hook => {
            let hook_x = rng.gen_range(0.46_f32..0.60_f32);
            push_local(
                out,
                x0,
                y0,
                w,
                h,
                &[
                    (hook_x, 0.05),
                    (hook_x, 0.82),
                    (hook_x - 0.08, 0.92),
                    (hook_x - 0.26, 0.92),
                    (hook_x - 0.30, 0.82),
                ],
            );
            let bar_y = rng.gen_range(0.28_f32..0.42_f32);
            push_local(out, x0, y0, w, h, &[(0.08, bar_y), (0.92, bar_y)]);
            if complexity >= 3 {
                push_local(out, x0, y0, w, h, &[(hook_x, 0.40), (0.18, 0.78)]);
            }
            if complexity >= 4 {
                let low_y = rng.gen_range(0.62_f32..0.76_f32);
                push_local(out, x0, y0, w, h, &[(0.20, low_y), (0.52, low_y)]);
            }
        }
        ComponentKind::Frame => {
            push_local(
                out,
                x0,
                y0,
                w,
                h,
                &[
                    (0.05, 0.05),
                    (0.95, 0.05),
                    (0.95, 0.95),
                    (0.05, 0.95),
                    (0.05, 0.05),
                ],
            );
            let bar_y = rng.gen_range(0.42_f32..0.58_f32);
            push_local(out, x0, y0, w, h, &[(0.05, bar_y), (0.95, bar_y)]);
            let stem_x = rng.gen_range(0.42_f32..0.58_f32);
            push_local(out, x0, y0, w, h, &[(stem_x, 0.05), (stem_x, bar_y)]);
        }
        ComponentKind::Roof => {
            push_local(out, x0, y0, w, h, &[(0.46, 0.04), (0.54, 0.14)]);
            push_local(out, x0, y0, w, h, &[(0.48, 0.20), (0.08, 0.46)]);
            push_local(out, x0, y0, w, h, &[(0.52, 0.20), (0.92, 0.46)]);
            push_local(out, x0, y0, w, h, &[(0.16, 0.44), (0.84, 0.44)]);
            if complexity >= 4 {
                push_local(out, x0, y0, w, h, &[(0.50, 0.44), (0.50, 0.90)]);
                push_local(out, x0, y0, w, h, &[(0.24, 0.72), (0.76, 0.72)]);
            }
        }
        ComponentKind::LeftRadical => {
            let stem_x = rng.gen_range(0.45_f32..0.60_f32);
            push_local(out, x0, y0, w, h, &[(stem_x, 0.06), (stem_x, 0.94)]);
            let bar_y = rng.gen_range(0.24_f32..0.38_f32);
            push_local(out, x0, y0, w, h, &[(0.08, bar_y), (0.94, bar_y)]);
            push_local(out, x0, y0, w, h, &[(stem_x, 0.34), (0.12, 0.74)]);
            if complexity >= 4 {
                let low_y = rng.gen_range(0.55_f32..0.70_f32);
                push_local(out, x0, y0, w, h, &[(0.35, low_y), (0.86, low_y)]);
            }
        }
    }
}

fn cjk_strokes(rng: &mut ChaCha20Rng) -> Vec<Vec<(f32, f32)>> {
    let mut out = Vec::new();
    match rng.gen_range(0..5) {
        0 => {
            let kind = random_component_kind(rng);
            let complexity = rng.gen_range(4..=5);
            add_component(&mut out, rng, 0.05, 0.05, 0.90, 0.90, kind, complexity);
        }
        1 => {
            let split = rng.gen_range(0.40_f32..0.54_f32);
            let left_complexity = rng.gen_range(3..=4);
            add_component(
                &mut out,
                rng,
                0.04,
                0.06,
                split - 0.07,
                0.88,
                ComponentKind::LeftRadical,
                left_complexity,
            );
            let kind = random_component_kind(rng);
            let right_complexity = rng.gen_range(3..=4);
            add_component(
                &mut out,
                rng,
                split + 0.04,
                0.07,
                0.95 - (split + 0.04),
                0.86,
                kind,
                right_complexity,
            );
        }
        2 => {
            let split = rng.gen_range(0.34_f32..0.48_f32);
            let top_kind = random_component_kind(rng);
            let top_complexity = rng.gen_range(3..=4);
            add_component(
                &mut out,
                rng,
                0.06,
                0.05,
                0.88,
                split - 0.07,
                top_kind,
                top_complexity,
            );
            let bottom_kind = random_component_kind(rng);
            let bottom_complexity = rng.gen_range(3..=4);
            let top = split + 0.04;
            add_component(
                &mut out,
                rng,
                0.07,
                top,
                0.86,
                0.92 - top,
                bottom_kind,
                bottom_complexity,
            );
        }
        3 => {
            let complexity = rng.gen_range(3..=4);
            add_component(
                &mut out,
                rng,
                0.05,
                0.05,
                0.90,
                0.90,
                ComponentKind::Frame,
                complexity,
            );
            if rng.gen_range(0..100) < 55 {
                let inner_kind = random_component_kind(rng);
                let inner_complexity = rng.gen_range(2..=3);
                add_component(
                    &mut out,
                    rng,
                    0.28,
                    0.22,
                    0.44,
                    0.56,
                    inner_kind,
                    inner_complexity,
                );
            }
        }
        _ => {
            let complexity = rng.gen_range(4..=5);
            add_component(
                &mut out,
                rng,
                0.05,
                0.04,
                0.90,
                0.90,
                ComponentKind::Roof,
                complexity,
            );
            if rng.gen_range(0..100) < 65 {
                let inner_kind = random_component_kind(rng);
                add_component(&mut out, rng, 0.24, 0.48, 0.52, 0.40, inner_kind, 2);
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// ASCII vector-stroke glyphs, normalized to [0.0, 1.0] x [0.0, 1.0] (y grows down)
// ---------------------------------------------------------------------------

fn ascii_glyph(ch: char) -> Option<&'static [Polyline]> {
    match ch {
        'A' => Some(&[
            &[(0.08, 0.95), (0.50, 0.05), (0.92, 0.95)],
            &[(0.26, 0.64), (0.74, 0.64)],
        ]),
        'B' => Some(&[
            &[(0.14, 0.05), (0.14, 0.95)],
            &[
                (0.14, 0.05),
                (0.60, 0.05),
                (0.82, 0.18),
                (0.82, 0.36),
                (0.62, 0.50),
                (0.14, 0.50),
            ],
            &[
                (0.62, 0.50),
                (0.86, 0.64),
                (0.86, 0.80),
                (0.64, 0.95),
                (0.14, 0.95),
            ],
        ]),
        'C' => Some(&[&[
            (0.88, 0.20),
            (0.72, 0.06),
            (0.42, 0.06),
            (0.18, 0.28),
            (0.18, 0.72),
            (0.42, 0.94),
            (0.72, 0.94),
            (0.88, 0.80),
        ]]),
        'D' => Some(&[
            &[(0.14, 0.05), (0.14, 0.95)],
            &[
                (0.14, 0.05),
                (0.50, 0.05),
                (0.82, 0.25),
                (0.88, 0.50),
                (0.82, 0.75),
                (0.50, 0.95),
                (0.14, 0.95),
            ],
        ]),
        'E' => Some(&[
            &[(0.86, 0.05), (0.16, 0.05), (0.16, 0.95), (0.86, 0.95)],
            &[(0.16, 0.50), (0.72, 0.50)],
        ]),
        'F' => Some(&[
            &[(0.86, 0.05), (0.16, 0.05), (0.16, 0.95)],
            &[(0.16, 0.50), (0.70, 0.50)],
        ]),
        'G' => Some(&[&[
            (0.88, 0.20),
            (0.72, 0.06),
            (0.42, 0.06),
            (0.18, 0.28),
            (0.18, 0.72),
            (0.42, 0.94),
            (0.72, 0.94),
            (0.88, 0.80),
            (0.88, 0.52),
            (0.56, 0.52),
        ]]),
        'H' => Some(&[
            &[(0.14, 0.05), (0.14, 0.95)],
            &[(0.86, 0.05), (0.86, 0.95)],
            &[(0.14, 0.50), (0.86, 0.50)],
        ]),
        'I' => Some(&[
            &[(0.24, 0.05), (0.76, 0.05)],
            &[(0.50, 0.05), (0.50, 0.95)],
            &[(0.24, 0.95), (0.76, 0.95)],
        ]),
        'J' => Some(&[&[
            (0.78, 0.05),
            (0.78, 0.74),
            (0.62, 0.94),
            (0.36, 0.94),
            (0.18, 0.76),
            (0.18, 0.62),
        ]]),
        'K' => Some(&[
            &[(0.16, 0.05), (0.16, 0.95)],
            &[(0.84, 0.05), (0.18, 0.56)],
            &[(0.38, 0.41), (0.88, 0.95)],
        ]),
        'L' => Some(&[&[(0.18, 0.05), (0.18, 0.95), (0.86, 0.95)]]),
        'M' => Some(&[&[
            (0.10, 0.95),
            (0.10, 0.05),
            (0.50, 0.62),
            (0.90, 0.05),
            (0.90, 0.95),
        ]]),
        'N' => Some(&[&[(0.14, 0.95), (0.14, 0.05), (0.86, 0.95), (0.86, 0.05)]]),
        'O' => Some(&[&[
            (0.50, 0.05),
            (0.72, 0.12),
            (0.86, 0.30),
            (0.90, 0.50),
            (0.86, 0.70),
            (0.72, 0.88),
            (0.50, 0.95),
            (0.28, 0.88),
            (0.14, 0.70),
            (0.10, 0.50),
            (0.14, 0.30),
            (0.28, 0.12),
            (0.50, 0.05),
        ]]),
        'P' => Some(&[
            &[(0.16, 0.05), (0.16, 0.95)],
            &[
                (0.16, 0.05),
                (0.62, 0.05),
                (0.84, 0.18),
                (0.84, 0.38),
                (0.62, 0.52),
                (0.16, 0.52),
            ],
        ]),
        'Q' => Some(&[
            &[
                (0.50, 0.05),
                (0.72, 0.12),
                (0.86, 0.30),
                (0.90, 0.50),
                (0.86, 0.70),
                (0.72, 0.88),
                (0.50, 0.95),
                (0.28, 0.88),
                (0.14, 0.70),
                (0.10, 0.50),
                (0.14, 0.30),
                (0.28, 0.12),
                (0.50, 0.05),
            ],
            &[(0.62, 0.72), (0.92, 0.98)],
        ]),
        'R' => Some(&[
            &[(0.16, 0.05), (0.16, 0.95)],
            &[
                (0.16, 0.05),
                (0.62, 0.05),
                (0.84, 0.18),
                (0.84, 0.36),
                (0.62, 0.50),
                (0.16, 0.50),
            ],
            &[(0.52, 0.50), (0.90, 0.95)],
        ]),
        'S' => Some(&[&[
            (0.84, 0.20),
            (0.70, 0.07),
            (0.45, 0.05),
            (0.24, 0.14),
            (0.18, 0.30),
            (0.32, 0.44),
            (0.60, 0.52),
            (0.80, 0.64),
            (0.84, 0.78),
            (0.68, 0.92),
            (0.42, 0.96),
            (0.18, 0.84),
        ]]),
        'T' => Some(&[&[(0.08, 0.05), (0.92, 0.05)], &[(0.50, 0.05), (0.50, 0.95)]]),
        'U' => Some(&[&[
            (0.14, 0.05),
            (0.14, 0.68),
            (0.30, 0.92),
            (0.50, 0.96),
            (0.70, 0.92),
            (0.86, 0.68),
            (0.86, 0.05),
        ]]),
        'V' => Some(&[&[(0.10, 0.05), (0.50, 0.95), (0.90, 0.05)]]),
        'W' => Some(&[&[
            (0.05, 0.05),
            (0.25, 0.95),
            (0.50, 0.38),
            (0.75, 0.95),
            (0.95, 0.05),
        ]]),
        'X' => Some(&[&[(0.12, 0.05), (0.88, 0.95)], &[(0.88, 0.05), (0.12, 0.95)]]),
        'Y' => Some(&[
            &[(0.10, 0.05), (0.50, 0.52), (0.90, 0.05)],
            &[(0.50, 0.52), (0.50, 0.95)],
        ]),
        'Z' => Some(&[&[(0.12, 0.05), (0.88, 0.05), (0.12, 0.95), (0.88, 0.95)]]),

        'a' => Some(&[
            &[
                (0.74, 0.46),
                (0.55, 0.40),
                (0.26, 0.48),
                (0.16, 0.68),
                (0.28, 0.90),
                (0.52, 0.94),
                (0.74, 0.78),
            ],
            &[(0.75, 0.42), (0.75, 0.95)],
        ]),
        'b' => Some(&[
            &[(0.16, 0.05), (0.16, 0.95)],
            &[
                (0.16, 0.56),
                (0.36, 0.41),
                (0.58, 0.42),
                (0.80, 0.56),
                (0.84, 0.74),
                (0.68, 0.92),
                (0.44, 0.95),
                (0.16, 0.82),
            ],
        ]),
        'c' => Some(&[&[
            (0.84, 0.52),
            (0.68, 0.41),
            (0.42, 0.43),
            (0.20, 0.62),
            (0.22, 0.82),
            (0.44, 0.95),
            (0.70, 0.92),
            (0.84, 0.82),
        ]]),
        'd' => Some(&[
            &[(0.82, 0.05), (0.82, 0.95)],
            &[
                (0.82, 0.56),
                (0.62, 0.41),
                (0.40, 0.42),
                (0.18, 0.58),
                (0.16, 0.76),
                (0.34, 0.93),
                (0.58, 0.95),
                (0.82, 0.82),
            ],
        ]),
        'e' => Some(&[
            &[(0.18, 0.68), (0.84, 0.68), (0.80, 0.50), (0.64, 0.40)],
            &[
                (0.64, 0.40),
                (0.38, 0.43),
                (0.18, 0.60),
                (0.24, 0.84),
                (0.46, 0.95),
                (0.70, 0.92),
                (0.84, 0.82),
            ],
        ]),
        'f' => Some(&[
            &[
                (0.76, 0.13),
                (0.58, 0.05),
                (0.38, 0.12),
                (0.32, 0.34),
                (0.32, 0.95),
            ],
            &[(0.10, 0.42), (0.68, 0.42)],
        ]),
        'g' => Some(&[
            &[
                (0.80, 0.46),
                (0.60, 0.40),
                (0.34, 0.46),
                (0.20, 0.62),
                (0.32, 0.80),
                (0.58, 0.82),
                (0.80, 0.68),
            ],
            &[
                (0.80, 0.42),
                (0.80, 0.86),
                (0.72, 0.98),
                (0.46, 1.00),
                (0.24, 0.92),
            ],
        ]),
        'h' => Some(&[
            &[(0.18, 0.05), (0.18, 0.95)],
            &[
                (0.18, 0.62),
                (0.36, 0.44),
                (0.60, 0.42),
                (0.80, 0.55),
                (0.82, 0.76),
                (0.82, 0.95),
            ],
        ]),
        'i' => Some(&[&[(0.48, 0.16), (0.52, 0.20)], &[(0.50, 0.42), (0.50, 0.95)]]),
        'j' => Some(&[
            &[(0.56, 0.16), (0.60, 0.20)],
            &[
                (0.58, 0.42),
                (0.58, 0.86),
                (0.50, 0.98),
                (0.30, 0.99),
                (0.18, 0.90),
            ],
        ]),
        'k' => Some(&[
            &[(0.18, 0.05), (0.18, 0.95)],
            &[(0.80, 0.42), (0.20, 0.72)],
            &[(0.38, 0.64), (0.84, 0.95)],
        ]),
        'l' => Some(&[&[(0.48, 0.05), (0.48, 0.90), (0.62, 0.95)]]),
        'm' => Some(&[
            &[(0.10, 0.42), (0.10, 0.95)],
            &[
                (0.10, 0.58),
                (0.24, 0.44),
                (0.40, 0.46),
                (0.48, 0.62),
                (0.48, 0.95),
            ],
            &[
                (0.48, 0.58),
                (0.62, 0.44),
                (0.78, 0.46),
                (0.88, 0.62),
                (0.88, 0.95),
            ],
        ]),
        'n' => Some(&[
            &[(0.18, 0.42), (0.18, 0.95)],
            &[
                (0.18, 0.62),
                (0.36, 0.44),
                (0.60, 0.42),
                (0.80, 0.55),
                (0.82, 0.76),
                (0.82, 0.95),
            ],
        ]),
        'o' => Some(&[&[
            (0.50, 0.42),
            (0.74, 0.50),
            (0.84, 0.68),
            (0.74, 0.88),
            (0.50, 0.95),
            (0.26, 0.88),
            (0.16, 0.68),
            (0.26, 0.50),
            (0.50, 0.42),
        ]]),
        'p' => Some(&[
            &[(0.18, 0.42), (0.18, 1.00)],
            &[
                (0.18, 0.56),
                (0.38, 0.41),
                (0.62, 0.42),
                (0.82, 0.58),
                (0.82, 0.76),
                (0.62, 0.92),
                (0.40, 0.93),
                (0.18, 0.80),
            ],
        ]),
        'q' => Some(&[
            &[(0.82, 0.42), (0.82, 1.00)],
            &[
                (0.82, 0.56),
                (0.62, 0.41),
                (0.38, 0.42),
                (0.18, 0.58),
                (0.18, 0.76),
                (0.38, 0.92),
                (0.60, 0.93),
                (0.82, 0.80),
            ],
        ]),
        'r' => Some(&[
            &[(0.24, 0.42), (0.24, 0.95)],
            &[(0.24, 0.62), (0.40, 0.46), (0.62, 0.42), (0.80, 0.50)],
        ]),
        's' => Some(&[&[
            (0.80, 0.52),
            (0.62, 0.42),
            (0.36, 0.44),
            (0.24, 0.56),
            (0.40, 0.66),
            (0.66, 0.72),
            (0.80, 0.82),
            (0.62, 0.93),
            (0.36, 0.94),
            (0.18, 0.84),
        ]]),
        't' => Some(&[
            &[(0.42, 0.12), (0.42, 0.86), (0.56, 0.95), (0.74, 0.93)],
            &[(0.16, 0.42), (0.78, 0.42)],
        ]),
        'u' => Some(&[
            &[
                (0.18, 0.42),
                (0.18, 0.74),
                (0.32, 0.92),
                (0.56, 0.93),
                (0.80, 0.74),
            ],
            &[(0.80, 0.42), (0.80, 0.95)],
        ]),
        'v' => Some(&[&[(0.12, 0.42), (0.50, 0.95), (0.88, 0.42)]]),
        'w' => Some(&[&[
            (0.06, 0.42),
            (0.26, 0.95),
            (0.50, 0.58),
            (0.74, 0.95),
            (0.94, 0.42),
        ]]),
        'x' => Some(&[&[(0.16, 0.42), (0.84, 0.95)], &[(0.84, 0.42), (0.16, 0.95)]]),
        'y' => Some(&[
            &[(0.14, 0.42), (0.52, 0.90)],
            &[(0.86, 0.42), (0.46, 0.98), (0.30, 1.00), (0.18, 0.92)],
        ]),
        'z' => Some(&[&[(0.18, 0.42), (0.84, 0.42), (0.16, 0.95), (0.86, 0.95)]]),

        '0' => Some(&[&[
            (0.50, 0.05),
            (0.70, 0.12),
            (0.84, 0.32),
            (0.86, 0.50),
            (0.84, 0.68),
            (0.70, 0.88),
            (0.50, 0.95),
            (0.30, 0.88),
            (0.16, 0.68),
            (0.14, 0.50),
            (0.16, 0.32),
            (0.30, 0.12),
            (0.50, 0.05),
        ]]),
        '1' => Some(&[
            &[(0.26, 0.26), (0.52, 0.05), (0.52, 0.95)],
            &[(0.26, 0.95), (0.78, 0.95)],
        ]),
        '2' => Some(&[&[
            (0.16, 0.26),
            (0.28, 0.10),
            (0.52, 0.05),
            (0.76, 0.12),
            (0.86, 0.30),
            (0.76, 0.50),
            (0.16, 0.95),
            (0.88, 0.95),
        ]]),
        '3' => Some(&[&[
            (0.16, 0.16),
            (0.40, 0.05),
            (0.68, 0.08),
            (0.84, 0.24),
            (0.70, 0.46),
            (0.46, 0.50),
            (0.72, 0.54),
            (0.86, 0.72),
            (0.72, 0.90),
            (0.44, 0.95),
            (0.16, 0.84),
        ]]),
        '4' => Some(&[
            &[(0.68, 0.05), (0.12, 0.66), (0.90, 0.66)],
            &[(0.68, 0.05), (0.68, 0.95)],
        ]),
        '5' => Some(&[&[
            (0.82, 0.05),
            (0.22, 0.05),
            (0.18, 0.45),
            (0.46, 0.38),
            (0.72, 0.42),
            (0.86, 0.58),
            (0.82, 0.80),
            (0.60, 0.93),
            (0.34, 0.95),
            (0.14, 0.84),
        ]]),
        '6' => Some(&[&[
            (0.80, 0.14),
            (0.58, 0.05),
            (0.36, 0.12),
            (0.20, 0.36),
            (0.18, 0.62),
            (0.30, 0.86),
            (0.52, 0.95),
            (0.76, 0.88),
            (0.86, 0.70),
            (0.76, 0.52),
            (0.52, 0.44),
            (0.28, 0.52),
            (0.18, 0.66),
        ]]),
        '7' => Some(&[&[(0.12, 0.05), (0.88, 0.05), (0.44, 0.95)]]),
        '8' => Some(&[&[
            (0.50, 0.50),
            (0.30, 0.42),
            (0.22, 0.26),
            (0.34, 0.10),
            (0.50, 0.05),
            (0.66, 0.10),
            (0.78, 0.26),
            (0.70, 0.42),
            (0.50, 0.50),
            (0.28, 0.60),
            (0.16, 0.76),
            (0.30, 0.92),
            (0.50, 0.96),
            (0.70, 0.92),
            (0.84, 0.76),
            (0.72, 0.60),
            (0.50, 0.50),
        ]]),
        '9' => Some(&[&[
            (0.82, 0.36),
            (0.70, 0.14),
            (0.50, 0.05),
            (0.28, 0.12),
            (0.16, 0.30),
            (0.24, 0.50),
            (0.50, 0.56),
            (0.76, 0.46),
            (0.84, 0.32),
            (0.80, 0.66),
            (0.62, 0.90),
            (0.36, 0.96),
            (0.18, 0.86),
        ]]),

        '-' => Some(&[&[(0.12, 0.52), (0.88, 0.52)]]),
        '_' => Some(&[&[(0.06, 0.92), (0.94, 0.92)]]),
        '.' => Some(&[&[(0.48, 0.88), (0.52, 0.90)]]),
        ':' => Some(&[&[(0.48, 0.32), (0.52, 0.34)], &[(0.48, 0.74), (0.52, 0.76)]]),
        '/' => Some(&[&[(0.18, 0.95), (0.82, 0.05)]]),
        '\\' => Some(&[&[(0.18, 0.05), (0.82, 0.95)]]),
        '@' => Some(&[
            &[
                (0.84, 0.42),
                (0.74, 0.30),
                (0.58, 0.34),
                (0.50, 0.52),
                (0.56, 0.70),
                (0.72, 0.72),
                (0.80, 0.58),
                (0.78, 0.36),
            ],
            &[
                (0.82, 0.50),
                (0.88, 0.72),
                (0.72, 0.90),
                (0.42, 0.94),
                (0.18, 0.76),
                (0.12, 0.48),
                (0.20, 0.22),
                (0.42, 0.06),
                (0.68, 0.06),
                (0.88, 0.20),
            ],
        ]),
        '#' => Some(&[
            &[(0.34, 0.08), (0.26, 0.92)],
            &[(0.68, 0.08), (0.60, 0.92)],
            &[(0.10, 0.34), (0.90, 0.34)],
            &[(0.08, 0.66), (0.88, 0.66)],
        ]),
        '!' => Some(&[&[(0.50, 0.06), (0.50, 0.66)], &[(0.50, 0.88), (0.50, 0.90)]]),
        '?' => Some(&[
            &[
                (0.20, 0.24),
                (0.30, 0.10),
                (0.50, 0.05),
                (0.72, 0.10),
                (0.82, 0.26),
                (0.72, 0.42),
                (0.52, 0.54),
                (0.50, 0.68),
            ],
            &[(0.50, 0.88), (0.50, 0.90)],
        ]),
        '+' => Some(&[&[(0.14, 0.50), (0.86, 0.50)], &[(0.50, 0.16), (0.50, 0.84)]]),
        '=' => Some(&[&[(0.14, 0.38), (0.86, 0.38)], &[(0.14, 0.64), (0.86, 0.64)]]),
        '%' => Some(&[
            &[(0.82, 0.08), (0.18, 0.92)],
            &[
                (0.28, 0.12),
                (0.36, 0.20),
                (0.28, 0.30),
                (0.20, 0.20),
                (0.28, 0.12),
            ],
            &[
                (0.72, 0.70),
                (0.80, 0.78),
                (0.72, 0.90),
                (0.64, 0.78),
                (0.72, 0.70),
            ],
        ]),
        '&' => Some(&[&[
            (0.84, 0.92),
            (0.30, 0.34),
            (0.26, 0.18),
            (0.40, 0.06),
            (0.56, 0.12),
            (0.60, 0.28),
            (0.24, 0.56),
            (0.20, 0.76),
            (0.38, 0.94),
            (0.60, 0.88),
            (0.84, 0.52),
        ]]),
        '*' => Some(&[
            &[(0.50, 0.20), (0.50, 0.80)],
            &[(0.24, 0.34), (0.76, 0.66)],
            &[(0.76, 0.34), (0.24, 0.66)],
        ]),
        '(' => Some(&[&[
            (0.68, 0.05),
            (0.44, 0.28),
            (0.38, 0.50),
            (0.44, 0.72),
            (0.68, 0.95),
        ]]),
        ')' => Some(&[&[
            (0.32, 0.05),
            (0.56, 0.28),
            (0.62, 0.50),
            (0.56, 0.72),
            (0.32, 0.95),
        ]]),
        '[' => Some(&[&[(0.68, 0.05), (0.36, 0.05), (0.36, 0.95), (0.68, 0.95)]]),
        ']' => Some(&[&[(0.32, 0.05), (0.64, 0.05), (0.64, 0.95), (0.32, 0.95)]]),
        '{' => Some(&[&[
            (0.68, 0.05),
            (0.50, 0.14),
            (0.44, 0.34),
            (0.44, 0.44),
            (0.28, 0.50),
            (0.44, 0.56),
            (0.44, 0.66),
            (0.50, 0.86),
            (0.68, 0.95),
        ]]),
        '}' => Some(&[&[
            (0.32, 0.05),
            (0.50, 0.14),
            (0.56, 0.34),
            (0.56, 0.44),
            (0.72, 0.50),
            (0.56, 0.56),
            (0.56, 0.66),
            (0.50, 0.86),
            (0.32, 0.95),
        ]]),
        ';' => Some(&[&[(0.48, 0.32), (0.52, 0.34)], &[(0.54, 0.72), (0.42, 0.96)]]),
        ',' => Some(&[&[(0.56, 0.74), (0.44, 0.98)]]),
        '"' => Some(&[&[(0.36, 0.08), (0.30, 0.34)], &[(0.64, 0.08), (0.58, 0.34)]]),
        '\'' => Some(&[&[(0.50, 0.08), (0.42, 0.34)]]),
        '<' => Some(&[&[(0.78, 0.14), (0.22, 0.50), (0.78, 0.86)]]),
        '>' => Some(&[&[(0.22, 0.14), (0.78, 0.50), (0.22, 0.86)]]),
        '|' => Some(&[&[(0.50, 0.05), (0.50, 0.95)]]),
        '~' => Some(&[&[
            (0.10, 0.52),
            (0.30, 0.36),
            (0.50, 0.48),
            (0.70, 0.64),
            (0.90, 0.48),
        ]]),
        '^' => Some(&[&[(0.20, 0.36), (0.50, 0.08), (0.80, 0.36)]]),
        '`' => Some(&[&[(0.36, 0.06), (0.56, 0.26)]]),
        '$' => Some(&[
            &[
                (0.84, 0.20),
                (0.70, 0.07),
                (0.45, 0.05),
                (0.24, 0.14),
                (0.18, 0.30),
                (0.32, 0.44),
                (0.60, 0.52),
                (0.80, 0.64),
                (0.84, 0.78),
                (0.68, 0.92),
                (0.42, 0.96),
                (0.18, 0.84),
            ],
            &[(0.50, 0.0), (0.50, 1.0)],
        ]),
        _ => None,
    }
}
