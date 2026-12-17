# safemosaic

`safemosaic` is a pure-Rust **anti-depix mosaic engine** built for screenshot tools, privacy redaction, and image anonymization. Instead of pixelating the original text directly, it **completely erases the selected region, synthesizes visually plausible meaningless gibberish text, and then applies a traditional block mosaic** — eliminating the information needed for Depix or AI de-pixelation attacks while preserving a natural mosaic appearance.

## Visual Demo

### Three-Stage Pipeline (Original → Meaningless Replacement → Final Anti-Depix Mosaic)

| 1. Original | 2. Replaced Gibberish (Pre-Mosaic) | 3. Final Anti-Depix Mosaic |
| :---: | :---: | :---: |
| ![Original](https://raw.githubusercontent.com/KrabsWong/safemosaic-rs/main/docs/assets/original.png) | ![Replaced Gibberish](https://raw.githubusercontent.com/KrabsWong/safemosaic-rs/main/docs/assets/replaced_text.png) | ![Anti-Depix Mosaic](https://raw.githubusercontent.com/KrabsWong/safemosaic-rs/main/docs/assets/antidepix_mosaic.png) |

### Full 2×2 Comparison

Top-Left: **Original** · Top-Right: **Replaced Gibberish** · Bottom-Left: **Traditional Mosaic** · Bottom-Right: **Anti-Depix Mosaic** (including light UI cards, dark terminal colored text, and a freehand brush stroke on Recovery Phrase):

![2x2 Comparison](https://raw.githubusercontent.com/KrabsWong/safemosaic-rs/main/docs/assets/compare_2x2.png)

## Features

- **Information-Theoretic Anti-Depix Redaction**: Reconstructs the background strictly from outer boundary pixels (zero original interior pixels retained), renders CSPRNG-generated meaningless text, and applies a classic block mosaic on top.
- **Configurable Mosaic Strength & Style**: Tune `block_size` (`>= 2`), fake-text `density` (`0.3..=2.0`), border expansion `padding` (preventing ascender/descender edge leakage), and switch between `AntiDepixText` and `Traditional` modes for side-by-side comparison.
- **Flexible Selection Modes**: Supports **rectangles (`Rect`)**, **freehand brush strokes (`Brush` capsule polylines)**, and **arbitrary binary masks (`Mask`)**. Pixels outside the expanded mask are guaranteed 100% untouched.
- **Light, Dark & Colored Text Adaptation**: Reconstructs solid or gradient backgrounds seamlessly from boundary pixels and estimates a coarse, quantized + jittered foreground ink color so light forms, dark terminals, and colored highlights blend naturally.
- **Zero OCR & Zero External Font Dependencies**: Includes a pure-Rust anti-aliased vector-stroke glyph renderer supporting `Mixed`, `Ascii`, `Cjk` (CJK-like multi-stroke ideographs), and `Digits` charsets. The core library depends only on `rand` and `rand_chacha`.
- **Flicker-Free Interactive Dragging**: Supports an optional `session_seed` (`Option<[u8; 32]>`). One-shot calls default to fresh OS CSPRNG entropy (`OsRng`), while screenshot tools can reuse a per-stroke random seed during mouse drag for rock-solid rendering with zero correlation to the original image.
- **Multi-Platform Integration**:
  - **Rust Library (`safemosaic`)**: Zero image codec dependencies; operates directly on `&mut [u8]` RGBA8 buffers.
  - **CLI Tool (`safemosaic-cli`)**: Provides the `safemosaic` binary with `apply` and `demo` subcommands, plus `--save-replaced` (inspect the pre-mosaic fake text) and `--compare` (2×2 comparison grid).
  - **C ABI (`safemosaic-ffi`)**: Exports `cdylib` / `staticlib` with a matching C99 header for integration into Swift, C++, C#, Python, or Go screenshot tools.

## How It Prevents Depix & AI De-Pixelation

Traditional block mosaic computes the mean color of original pixels within each block, making the output a **deterministic linear projection** of the underlying glyphs. Tools like Depix and neural de-pixelation models exploit known font metrics and layout priors to recover passwords, phone numbers, tokens, and short phrases from those block averages.

`safemosaic` breaks that link in three stages:

1. **Boundary-Only Background Reconstruction (Zero Original Interior Pixels Retained)**  
   The active mask is dilated by `padding` pixels. Every pixel inside the expanded mask is overwritten using inverse-distance weighted interpolation strictly from original pixels in the 1..=3 px ring *outside* the mask (per-row left/right and per-column top/bottom nearest inactive pixels). No interior pixels enter the reconstructed background.
2. **CSPRNG Meaningless Text Synthesis**  
   Before erasure, only coarse style signals are extracted: a quantized foreground ink color (16-level quantization + ±6 CSPRNG RGB jitter) and a coarse font-height bucket (`14 / 18 / 22 / 28` px + ±15% jitter). A `ChaCha20Rng` stream (seeded from `OsRng` by default) then generates completely unrelated random text with randomized offsets, word spacing, line heights, glyph opacity, and stroke width — avoiding exact word-length or line-layout side channels.
3. **Mask-Isolated Block Mosaic**  
   Classic `block_size × block_size` box-average pixelation is applied over the replaced region. Each block averages **strictly over active masked pixels** within that block, so unmasked neighboring text can never bleed into boundary blocks, and outside pixels remain bit-for-bit identical.

## Workspace Layout

```text
.
├── Cargo.toml
├── LICENSE
├── README.md
└── crates/
    ├── safemosaic/                 # Pure-Rust core engine (depends only on rand + rand_chacha)
    │   ├── Cargo.toml
    │   ├── LICENSE
    │   └── src/
    │       ├── lib.rs              # Public API re-exports
    │       ├── config.rs           # MosaicConfig / MosaicMode / Charset
    │       ├── error.rs            # MosaicError
    │       ├── image.rs            # RgbaImageMut / Rect / Point / Mask (incl. capsule brush)
    │       ├── background.rs       # Boundary-only background erase & coarse style estimation
    │       ├── glyph.rs            # Pure-Rust anti-aliased SDF stroke glyphs & gibberish renderer
    │       ├── mosaic.rs           # Traditional & AntiDepixText mosaic pipeline
    │       └── tests.rs            # Unit & anti-leakage tests
    ├── safemosaic-cli/             # CLI & 960x540 visual demo generator (`safemosaic` binary)
    │   ├── Cargo.toml
    │   ├── LICENSE
    │   └── src/main.rs
    └── safemosaic-ffi/             # C ABI bindings (cdylib + staticlib + rlib)
        ├── include/safemosaic.h    # C99 header
        ├── examples/smoke_test.c   # C ABI smoke test
        └── src/lib.rs
```

## Quick Start

Install from crates.io:

```bash
# Install the CLI (provides the `safemosaic` executable)
cargo install safemosaic-cli

# Add the core library to your Rust project
cargo add safemosaic
```

Build and test from source:

```bash
# Run all workspace tests
cargo test --workspace

# Run Clippy with zero warnings
cargo clippy --workspace --all-targets -- -D warnings

# Build release artifacts
cargo build --workspace --release

# Generate the 5 visual demo PNGs
cargo run --release -p safemosaic-cli -- demo --output-dir ./demo_output
```

The `demo` subcommand writes five PNGs to the output directory:

| File | Description |
| --- | --- |
| `original.png` | Synthetic 960×540 mock screenshot (light account card + dark terminal panel) |
| `replaced_text.png` | Intermediate stage: erased background + meaningless gibberish text (before mosaic) |
| `traditional_mosaic.png` | Classic block mosaic applied directly to the original text |
| `antidepix_mosaic.png` | Full `AntiDepixText` pipeline output |
| `compare_2x2.png` | 2×2 comparison grid: Top-Left Original, Top-Right Replaced, Bottom-Left Traditional, Bottom-Right Anti-Depix |

## CLI Usage

### `demo`

```text
safemosaic demo [-o, --output-dir <DIR>] [--block-size <U32>]
```

- `-o, --output-dir`: Output directory (default: `./demo_output`)
- `--block-size`: Mosaic block size in pixels (default: `10`, must be `>= 2`)

### `apply`

```text
safemosaic apply -i <INPUT> -o <OUTPUT>
    [--rect <X,Y,W,H>]... [--brush <X1,Y1;X2,Y2;...>]...
    [--brush-radius <F32>] [--block-size <U32>]
    [--mode <anti-depix|traditional>] [--charset <mixed|ascii|cjk|digits>]
    [--padding <U32>] [--density <F32>]
    [--save-replaced <PATH>] [--compare <PATH>]
```

| Flag | Default | Description |
| --- | --- | --- |
| `-i, --input` | required | Input image path (PNG, JPEG, WebP, BMP, etc.) |
| `-o, --output` | required | Output image path |
| `--rect X,Y,W,H` | — | Rectangular region (repeatable; clamped to image bounds) |
| `--brush X1,Y1;X2,Y2;...` | — | Capsule brush polyline (repeatable; single point renders a dot) |
| `--brush-radius` | `18.0` | Brush radius in pixels |
| `--block-size` | `12` | Mosaic block size in pixels (`>= 2`) |
| `--mode` | `anti-depix` | `anti-depix` or `traditional` |
| `--charset` | `mixed` | Fake-text charset: `mixed`, `ascii`, `cjk`, or `digits` |
| `--padding` | `2` | Extra mask dilation in pixels to prevent border stroke leakage |
| `--density` | `1.0` | Fake-text fill density (`0.3..=2.0`) |
| `--save-replaced` | — | Also save the pre-mosaic meaningless-text intermediate image |
| `--compare` | — | Also save a 2×2 comparison PNG (Original / Replaced / Traditional / Anti-Depix) |

Example:

```bash
safemosaic apply \
  -i ./demo_output/original.png \
  -o ./demo_output/cli_output.png \
  --rect 74,177,300,30 \
  --rect 74,249,252,30 \
  --brush "90,408;170,410;250,410;394,408" \
  --brush-radius 16.5 \
  --block-size 10 \
  --charset mixed \
  --padding 2 \
  --density 1.0 \
  --save-replaced ./demo_output/cli_replaced.png \
  --compare ./demo_output/cli_compare_2x2.png
```

## Rust Library Usage

Add `safemosaic` to your `Cargo.toml`:

```toml
[dependencies]
safemosaic = "0.1.0"
```

Example:

```rust
use safemosaic::{
    apply_brush, apply_rect, replace_rect_only, Charset, MosaicConfig, MosaicMode,
    Point, Rect, RgbaImageMut,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let width = 640u32;
    let height = 360u32;
    // Raw RGBA8 pixel buffer (length must equal width * height * 4).
    let mut pixels = vec![255u8; (width * height * 4) as usize];

    let mut img = RgbaImageMut::new(&mut pixels, width, height)?;
    let config = MosaicConfig {
        block_size: 10,
        mode: MosaicMode::AntiDepixText,
        charset: Charset::Mixed,
        padding: 2,
        density: 1.0,
        // None: fresh OS CSPRNG seed on every call.
        // Some([u8; 32]): deterministic output for flicker-free dragging in screenshot apps.
        session_seed: None,
    };

    // Rectangular redaction
    apply_rect(&mut img, Rect::new(40, 60, 280, 36), &config)?;

    // Freehand capsule brush stroke
    let stroke = [Point::new(80.0, 180.0), Point::new(260.0, 184.0)];
    apply_brush(&mut img, &stroke, 18.0, &config)?;

    // Inspect the meaningless-text replacement stage without final pixelation
    let mut preview = pixels.clone();
    let mut preview_img = RgbaImageMut::new(&mut preview, width, height)?;
    replace_rect_only(&mut preview_img, Rect::new(40, 240, 280, 36), &config)?;

    Ok(())
}
```

Additional core APIs:

- `Mask::from_rect`, `Mask::from_brush_strokes`, `Mask::from_raw`, `Mask::dilate`
- `apply_mask`, `replace_mask_only`
- `safemosaic::draw_text`, `safemosaic::measure_text`
- `MosaicConfig::validate` (returns `MosaicError` on invalid `block_size`, `density`, brush radius, or buffer dimensions)

## C FFI Integration

The C99 header lives at `crates/safemosaic-ffi/include/safemosaic.h`. `SafeMosaicConfig` and `SafeMosaicPoint` match the Rust `#[repr(C)]` layout.

```c
#include "safemosaic.h"

SafeMosaicConfig cfg = safemosaic_config_default(); // block_size=12, anti-depix, mixed, padding=2, density=1.0
cfg.block_size = 10;

int rc = safemosaic_apply_rect(rgba, width, height, x, y, w, h, &cfg);
if (rc != SAFEMOSAIC_OK) { /* handle error */ }
```

Exported functions:

| Function | Description |
| --- | --- |
| `safemosaic_config_default()` | Returns default `SafeMosaicConfig` |
| `safemosaic_apply_rect(rgba, width, height, x, y, rect_w, rect_h, config)` | Redacts a non-empty in-bounds rectangle |
| `safemosaic_apply_mask(rgba, width, height, mask, config)` | Redacts pixels where `mask[i] != 0` (`width * height` bytes) |
| `safemosaic_apply_brush(rgba, width, height, points, point_count, radius, config)` | Redacts a capsule brush polyline (`point_count > 0`, `radius > 0`) |

Error codes (`0` = success, negative = error):

| Constant | Value | Meaning |
| --- | --- | --- |
| `SAFEMOSAIC_OK` | `0` | Success |
| `SAFEMOSAIC_ERR_NULL_POINTER` | `-1` | Required pointer was NULL |
| `SAFEMOSAIC_ERR_INVALID_ARGUMENT` | `-2` | Invalid dimensions, parameters, or configuration |
| `SAFEMOSAIC_ERR_OUT_OF_BOUNDS` | `-3` | Rectangle exceeds image bounds |
| `SAFEMOSAIC_ERR_PROCESSING` | `-4` | Internal error caught at the FFI boundary |

Mode values: `0 = AntiDepixText`, `1 = Traditional`. Charset values: `0 = Mixed`, `1 = Ascii`, `2 = Cjk`, `3 = Digits`. Set `has_session_seed != 0` to use `session_seed[32]` for deterministic interactive strokes; otherwise fresh OS CSPRNG randomness is used on every call.

### Building and Running the C Smoke Test (macOS)

```bash
cargo build --release -p safemosaic-ffi

clang -std=c99 -Wall -Wextra -Werror \
  -I crates/safemosaic-ffi/include \
  crates/safemosaic-ffi/examples/smoke_test.c \
  -L target/release -lsafemosaic_ffi \
  -Wl,-rpath,"$(pwd)/target/release" \
  -o /tmp/safemosaic_smoke_test

/tmp/safemosaic_smoke_test
```

On Linux, link against `libsafemosaic_ffi.so` (using `LD_LIBRARY_PATH=target/release` or `-Wl,-rpath,'$ORIGIN'`), or statically link `target/release/libsafemosaic_ffi.a` (`safemosaic_ffi.lib` on Windows).

## Verification

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo build --workspace --release
cargo run --release -p safemosaic-cli -- demo --output-dir ./demo_output
```

## Inspiration & Acknowledgments

The core idea behind `safemosaic` — replacing sensitive text with meaningless content before applying a mosaic so it cannot be recovered — was inspired by **[yetone](https://github.com/yetone)**.

## License

Licensed under the [MIT License](LICENSE).
