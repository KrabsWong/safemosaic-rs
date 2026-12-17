use std::fmt;

/// Errors returned by the safemosaic core API.
#[derive(Debug, Clone, PartialEq)]
pub enum MosaicError {
    /// Image width or height is zero (or overflows addressable memory).
    InvalidDimensions { width: u32, height: u32 },
    /// The RGBA buffer length does not equal `width * height * 4`.
    BufferSizeMismatch { expected: usize, actual: usize },
    /// `block_size` must be at least 2.
    InvalidBlockSize(u32),
    /// `density` must be finite and within `0.3..=2.0`.
    InvalidDensity(f32),
    /// The mask dimensions do not match the target image dimensions.
    MaskDimensionMismatch {
        image_width: u32,
        image_height: u32,
        mask_width: u32,
        mask_height: u32,
    },
    /// Brush radius must be finite and greater than zero.
    InvalidBrushRadius(f32),
}

impl fmt::Display for MosaicError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidDimensions { width, height } => {
                write!(f, "invalid image dimensions: {width}x{height}")
            }
            Self::BufferSizeMismatch { expected, actual } => write!(
                f,
                "RGBA buffer size mismatch: expected {expected} bytes, got {actual}"
            ),
            Self::InvalidBlockSize(size) => {
                write!(f, "invalid block_size {size}: must be at least 2")
            }
            Self::InvalidDensity(density) => {
                write!(f, "invalid density {density}: must be finite and within 0.3..=2.0")
            }
            Self::MaskDimensionMismatch {
                image_width,
                image_height,
                mask_width,
                mask_height,
            } => write!(
                f,
                "mask dimensions {mask_width}x{mask_height} do not match image dimensions {image_width}x{image_height}"
            ),
            Self::InvalidBrushRadius(radius) => {
                write!(f, "invalid brush radius {radius}: must be finite and greater than zero")
            }
        }
    }
}

impl std::error::Error for MosaicError {}
