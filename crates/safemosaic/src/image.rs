use crate::error::MosaicError;

/// A mutable view over a tightly packed RGBA8 image buffer.
#[derive(Debug)]
pub struct RgbaImageMut<'a> {
    /// Tightly packed RGBA pixels (`width * height * 4` bytes).
    pub data: &'a mut [u8],
    /// Image width in pixels.
    pub width: u32,
    /// Image height in pixels.
    pub height: u32,
}

impl<'a> RgbaImageMut<'a> {
    /// Create a validated mutable RGBA view.
    pub fn new(data: &'a mut [u8], width: u32, height: u32) -> Result<Self, MosaicError> {
        let expected = expected_rgba_len(width, height)
            .ok_or(MosaicError::InvalidDimensions { width, height })?;
        if data.len() != expected {
            return Err(MosaicError::BufferSizeMismatch {
                expected,
                actual: data.len(),
            });
        }
        Ok(Self {
            data,
            width,
            height,
        })
    }

    /// Number of pixels in the image.
    pub fn pixel_count(&self) -> usize {
        self.width as usize * self.height as usize
    }

    /// Read one pixel. Returns `None` when out of bounds.
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let index = (y as usize * self.width as usize + x as usize) * 4;
        let px = &self.data[index..index + 4];
        Some([px[0], px[1], px[2], px[3]])
    }

    /// Write one pixel. Returns `false` when out of bounds.
    pub fn set_pixel(&mut self, x: u32, y: u32, rgba: [u8; 4]) -> bool {
        if x >= self.width || y >= self.height {
            return false;
        }
        let index = (y as usize * self.width as usize + x as usize) * 4;
        self.data[index..index + 4].copy_from_slice(&rgba);
        true
    }
}

/// Compute `width * height * 4`, rejecting zero dimensions and overflow.
fn expected_rgba_len(width: u32, height: u32) -> Option<usize> {
    if width == 0 || height == 0 {
        return None;
    }
    (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)
}

/// An axis-aligned rectangle in image pixel coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    /// Construct a rectangle.
    pub const fn new(x: u32, y: u32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// Exclusive right edge, saturating at `u32::MAX`.
    pub const fn right(&self) -> u32 {
        self.x.saturating_add(self.width)
    }

    /// Exclusive bottom edge, saturating at `u32::MAX`.
    pub const fn bottom(&self) -> u32 {
        self.y.saturating_add(self.height)
    }

    /// Whether the rectangle has zero area.
    pub const fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    /// Clip this rectangle to an image of `image_width x image_height`.
    pub fn intersect(&self, image_width: u32, image_height: u32) -> Option<Self> {
        let x0 = self.x.min(image_width);
        let y0 = self.y.min(image_height);
        let x1 = self.right().min(image_width);
        let y1 = self.bottom().min(image_height);
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        Some(Self {
            x: x0,
            y: y0,
            width: x1 - x0,
            height: y1 - y0,
        })
    }
}

/// A point in floating-point image coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    /// Construct a point.
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

/// A binary mask (`0` = inactive, `255` = active) matching an image's dimensions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mask {
    width: u32,
    height: u32,
    data: Vec<u8>,
}

impl Mask {
    fn empty(width: u32, height: u32) -> Self {
        let len = (width as usize).saturating_mul(height as usize);
        Self {
            width,
            height,
            data: vec![0; len],
        }
    }

    /// Build a binary mask from a rectangle, clipped to the image bounds.
    pub fn from_rect(image_width: u32, image_height: u32, rect: Rect) -> Self {
        let mut mask = Self::empty(image_width, image_height);
        let Some(clipped) = rect.intersect(image_width, image_height) else {
            return mask;
        };
        let row_start = clipped.x as usize;
        let row_end = clipped.right() as usize;
        for y in clipped.y..clipped.bottom() {
            let base = y as usize * image_width as usize;
            mask.data[base + row_start..base + row_end].fill(255);
        }
        mask
    }

    /// Build a binary mask by rasterizing connected capsule strokes and single-point dots.
    ///
    /// Coordinates are in image pixel space. Empty input, non-finite coordinates, or a
    /// non-positive radius yields an empty mask.
    pub fn from_brush_strokes(
        image_width: u32,
        image_height: u32,
        points: &[Point],
        radius: f32,
    ) -> Self {
        let mut mask = Self::empty(image_width, image_height);
        if points.is_empty()
            || image_width == 0
            || image_height == 0
            || !radius.is_finite()
            || radius <= 0.0
        {
            return mask;
        }

        let radius_sq = radius * radius;
        let width = image_width as usize;
        let height = image_height as usize;

        // Every point is drawn as a dot so that single-point brushes and joints are round.
        for point in points {
            if point.x.is_finite() && point.y.is_finite() {
                rasterize_capsule(
                    &mut mask.data,
                    width,
                    height,
                    *point,
                    *point,
                    radius,
                    radius_sq,
                );
            }
        }

        // Adjacent points form capsules.
        for pair in points.windows(2) {
            if pair[0].x.is_finite()
                && pair[0].y.is_finite()
                && pair[1].x.is_finite()
                && pair[1].y.is_finite()
            {
                rasterize_capsule(
                    &mut mask.data,
                    width,
                    height,
                    pair[0],
                    pair[1],
                    radius,
                    radius_sq,
                );
            }
        }

        mask
    }

    /// Build a mask from raw bytes of any nonzero/zero convention.
    ///
    /// Nonzero values are normalized to `255`. If `data` has the wrong length it is
    /// truncated or zero-padded to `width * height` bytes.
    pub fn from_raw(width: u32, height: u32, data: Vec<u8>) -> Self {
        let expected = (width as usize).saturating_mul(height as usize);
        let mut normalized = vec![0u8; expected];
        let copy_len = data.len().min(expected);
        for (dst, src) in normalized.iter_mut().zip(data.iter().take(copy_len)) {
            *dst = if *src == 0 { 0 } else { 255 };
        }
        Self {
            width,
            height,
            data: normalized,
        }
    }

    /// Mask width in pixels.
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Mask height in pixels.
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Raw binary mask bytes (`0` or `255`), row-major.
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// Whether pixel `(x, y)` is active. Out-of-bounds pixels are inactive.
    pub fn is_active(&self, x: u32, y: u32) -> bool {
        if x >= self.width || y >= self.height {
            return false;
        }
        self.data[y as usize * self.width as usize + x as usize] != 0
    }

    /// Number of active pixels.
    pub fn active_count(&self) -> usize {
        self.data.iter().filter(|&&value| value != 0).count()
    }

    /// Tight bounding box of all active pixels, or `None` when the mask is empty.
    pub fn bounding_box(&self) -> Option<Rect> {
        let width = self.width as usize;
        let height = self.height as usize;
        if width == 0 || height == 0 {
            return None;
        }
        let mut min_x = usize::MAX;
        let mut min_y = usize::MAX;
        let mut max_x = 0usize;
        let mut max_y = 0usize;
        let mut found = false;
        for y in 0..height {
            let row = &self.data[y * width..(y + 1) * width];
            let Some(first) = row.iter().position(|&value| value != 0) else {
                continue;
            };
            let last = row.iter().rposition(|&value| value != 0).unwrap_or(first);
            found = true;
            min_x = min_x.min(first);
            max_x = max_x.max(last);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
        if !found {
            return None;
        }
        Some(Rect {
            x: min_x as u32,
            y: min_y as u32,
            width: (max_x - min_x + 1) as u32,
            height: (max_y - min_y + 1) as u32,
        })
    }

    /// Grow the active mask by `radius` pixels in a square (Chebyshev) neighborhood.
    ///
    /// The dilation is separable and runs in `O(width * height)` time regardless of radius.
    pub fn dilate(&self, radius: u32) -> Self {
        if radius == 0 || self.width == 0 || self.height == 0 {
            return self.clone();
        }
        let width = self.width as usize;
        let height = self.height as usize;
        let r = radius as usize;

        // Horizontal pass using a per-row prefix sum.
        let mut horizontal = vec![0u8; width * height];
        let mut prefix = vec![0u32; width + 1];
        for y in 0..height {
            prefix[0] = 0;
            let row = &self.data[y * width..(y + 1) * width];
            for (x, &value) in row.iter().enumerate() {
                prefix[x + 1] = prefix[x] + u32::from(value != 0);
            }
            let out_row = &mut horizontal[y * width..(y + 1) * width];
            for (x, out_pixel) in out_row.iter_mut().enumerate() {
                let lo = x.saturating_sub(r);
                let hi = (x.saturating_add(r)).min(width - 1);
                if prefix[hi + 1] > prefix[lo] {
                    *out_pixel = 1;
                }
            }
        }

        // Vertical pass using a per-column prefix sum.
        let mut output = vec![0u8; width * height];
        let mut prefix = vec![0u32; height + 1];
        for x in 0..width {
            prefix[0] = 0;
            for y in 0..height {
                prefix[y + 1] = prefix[y] + u32::from(horizontal[y * width + x] != 0);
            }
            for y in 0..height {
                let lo = y.saturating_sub(r);
                let hi = (y.saturating_add(r)).min(height - 1);
                if prefix[hi + 1] > prefix[lo] {
                    output[y * width + x] = 255;
                }
            }
        }

        Self {
            width: self.width,
            height: self.height,
            data: output,
        }
    }
}

/// Rasterize one capsule (or a dot when `a == b`) into a binary mask.
fn rasterize_capsule(
    mask_data: &mut [u8],
    width: usize,
    height: usize,
    a: Point,
    b: Point,
    radius: f32,
    radius_sq: f32,
) {
    let min_x = (a.x.min(b.x) - radius).floor();
    let max_x = (a.x.max(b.x) + radius).ceil();
    let min_y = (a.y.min(b.y) - radius).floor();
    let max_y = (a.y.max(b.y) + radius).ceil();

    if width == 0 || height == 0 {
        return;
    }
    let max_pixel_x = width as f32 - 1.0;
    let max_pixel_y = height as f32 - 1.0;
    if max_x < 0.0 || max_y < 0.0 || min_x > max_pixel_x || min_y > max_pixel_y {
        return;
    }

    let x_start = min_x.max(0.0).min(max_pixel_x) as usize;
    let y_start = min_y.max(0.0).min(max_pixel_y) as usize;
    let x_end = max_x.max(0.0).min(max_pixel_x) as usize;
    let y_end = max_y.max(0.0).min(max_pixel_y) as usize;

    let mut y = y_start;
    while y <= y_end {
        let py = y as f32 + 0.5;
        let row = y * width;
        let mut x = x_start;
        while x <= x_end {
            let px = x as f32 + 0.5;
            if distance_sq_to_segment(px, py, a, b) <= radius_sq + 1.0e-4 {
                mask_data[row + x] = 255;
            }
            x += 1;
        }
        y += 1;
    }
}

/// Squared Euclidean distance from `(px, py)` to the segment `a -> b`.
fn distance_sq_to_segment(px: f32, py: f32, a: Point, b: Point) -> f32 {
    let vx = b.x - a.x;
    let vy = b.y - a.y;
    let wx = px - a.x;
    let wy = py - a.y;
    let len_sq = vx * vx + vy * vy;
    let t = if len_sq > 1.0e-12 {
        ((wx * vx + wy * vy) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let dx = px - (a.x + t * vx);
    let dy = py - (a.y + t * vy);
    dx * dx + dy * dy
}
