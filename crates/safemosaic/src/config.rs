use crate::error::MosaicError;

/// Rendering mode for the masked region.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MosaicMode {
    /// Erase the original content, render CSPRNG gibberish text, then apply block mosaic.
    AntiDepixText,
    /// Apply classic block mosaic directly to the original masked pixels.
    Traditional,
}

/// Character repertoire used for the meaningless replacement text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Charset {
    /// Mixture of ASCII letters, digits, symbols and CJK-like ideographs.
    Mixed,
    /// ASCII letters, digits and symbols only.
    Ascii,
    /// CJK-like ideographs only.
    Cjk,
    /// Decimal digits only.
    Digits,
}

/// Configuration for all safemosaic operations.
#[derive(Debug, Clone, PartialEq)]
pub struct MosaicConfig {
    /// Side length of a mosaic block in pixels. Must be at least 2.
    pub block_size: u32,
    /// Pipeline mode.
    pub mode: MosaicMode,
    /// Character repertoire for generated replacement text.
    pub charset: Charset,
    /// Pixels added around the mask to prevent border stroke leakage.
    pub padding: u32,
    /// Replacement text density. Must be within `0.3..=2.0`.
    pub density: f32,
    /// Optional deterministic seed. `None` uses a fresh OS CSPRNG seed on every call.
    pub session_seed: Option<[u8; 32]>,
}

impl Default for MosaicConfig {
    fn default() -> Self {
        Self {
            block_size: 12,
            mode: MosaicMode::AntiDepixText,
            charset: Charset::Mixed,
            padding: 2,
            density: 1.0,
            session_seed: None,
        }
    }
}

impl MosaicConfig {
    /// Minimum accepted block size.
    pub const MIN_BLOCK_SIZE: u32 = 2;
    /// Minimum accepted density.
    pub const MIN_DENSITY: f32 = 0.3;
    /// Maximum accepted density.
    pub const MAX_DENSITY: f32 = 2.0;

    /// Validate configuration values that cannot be repaired silently.
    pub fn validate(&self) -> Result<(), MosaicError> {
        if self.block_size < Self::MIN_BLOCK_SIZE {
            return Err(MosaicError::InvalidBlockSize(self.block_size));
        }
        if !self.density.is_finite()
            || !(Self::MIN_DENSITY..=Self::MAX_DENSITY).contains(&self.density)
        {
            return Err(MosaicError::InvalidDensity(self.density));
        }
        Ok(())
    }
}
