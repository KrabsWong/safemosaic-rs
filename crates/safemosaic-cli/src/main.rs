use std::error::Error;
use std::fs;
use std::io;
use std::path::Path;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand, ValueEnum};
use image::{Rgba, RgbaImage};
use safemosaic::{
    apply_brush, apply_rect, draw_text, measure_text, replace_mask_only, replace_rect_only,
    Charset, Mask, MosaicConfig, MosaicMode, Point, Rect, RgbaImageMut,
};

type CliResult = Result<(), Box<dyn Error>>;

#[derive(Debug, Parser)]
#[command(
    name = "safemosaic",
    version,
    about = "Anti-depix mosaic toolkit for screenshots"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Apply anti-depix (or traditional) mosaic to an existing image
    Apply(ApplyArgs),
    /// Generate a synthetic 960x540 demo screenshot and all comparison outputs
    Demo(DemoArgs),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum ModeArg {
    #[value(name = "anti-depix")]
    AntiDepix,
    Traditional,
}

impl From<ModeArg> for MosaicMode {
    fn from(value: ModeArg) -> Self {
        match value {
            ModeArg::AntiDepix => Self::AntiDepixText,
            ModeArg::Traditional => Self::Traditional,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum CharsetArg {
    Mixed,
    Ascii,
    Cjk,
    Digits,
}

impl From<CharsetArg> for Charset {
    fn from(value: CharsetArg) -> Self {
        match value {
            CharsetArg::Mixed => Self::Mixed,
            CharsetArg::Ascii => Self::Ascii,
            CharsetArg::Cjk => Self::Cjk,
            CharsetArg::Digits => Self::Digits,
        }
    }
}

#[derive(Debug, Args)]
struct ApplyArgs {
    /// Input image path
    #[arg(short, long, value_name = "PATH")]
    input: PathBuf,
    /// Output image path (format determined by extension)
    #[arg(short, long, value_name = "PATH")]
    output: PathBuf,
    /// Rectangular region X,Y,W,H (repeatable)
    #[arg(long = "rect", value_name = "X,Y,W,H", value_parser = parse_rect)]
    rects: Vec<Rect>,
    /// Brush stroke X1,Y1;X2,Y2;... (repeatable)
    #[arg(long = "brush", value_name = "X1,Y1;X2,Y2;...", value_parser = parse_brush)]
    brushes: Vec<BrushSpec>,
    /// Brush stroke radius in pixels
    #[arg(long = "brush-radius", default_value_t = 18.0, value_name = "F32")]
    brush_radius: f32,
    /// Mosaic block size in pixels (>= 2)
    #[arg(long = "block-size", default_value_t = 12, value_name = "U32")]
    block_size: u32,
    /// Mosaic mode
    #[arg(long, value_enum, default_value_t = ModeArg::AntiDepix)]
    mode: ModeArg,
    /// Character set for meaningless replacement text
    #[arg(long, value_enum, default_value_t = CharsetArg::Mixed)]
    charset: CharsetArg,
    /// Border padding in pixels added around the mask
    #[arg(long, default_value_t = 2, value_name = "U32")]
    padding: u32,
    /// Replacement text density (0.3..=2.0)
    #[arg(long, default_value_t = 1.0, value_name = "F32")]
    density: f32,
    /// Also save the pre-mosaic replaced meaningless text image
    #[arg(long = "save-replaced", value_name = "PATH")]
    save_replaced: Option<PathBuf>,
    /// Also save a 2x2 grid: original | replaced / traditional | anti-depix
    #[arg(long = "compare", value_name = "PATH")]
    compare: Option<PathBuf>,
}

#[derive(Debug, Args)]
struct DemoArgs {
    /// Directory where the five demo PNGs are written
    #[arg(short, long, default_value = "./demo_output", value_name = "DIR")]
    output_dir: PathBuf,
    /// Mosaic block size in pixels (>= 2)
    #[arg(long = "block-size", default_value_t = 10, value_name = "U32")]
    block_size: u32,
}

#[derive(Debug, Clone)]
struct BrushSpec(Vec<Point>);

fn parse_rect(value: &str) -> Result<Rect, String> {
    let parts: Vec<&str> = value.split(',').map(str::trim).collect();
    if parts.len() != 4 {
        return Err(format!(
            "invalid rect '{value}': expected X,Y,W,H with four unsigned integers"
        ));
    }
    let x = parts[0].parse::<u32>().map_err(|_| {
        format!(
            "invalid rect x '{}': expected an unsigned integer",
            parts[0]
        )
    })?;
    let y = parts[1].parse::<u32>().map_err(|_| {
        format!(
            "invalid rect y '{}': expected an unsigned integer",
            parts[1]
        )
    })?;
    let width = parts[2].parse::<u32>().map_err(|_| {
        format!(
            "invalid rect width '{}': expected an unsigned integer",
            parts[2]
        )
    })?;
    let height = parts[3].parse::<u32>().map_err(|_| {
        format!(
            "invalid rect height '{}': expected an unsigned integer",
            parts[3]
        )
    })?;
    Ok(Rect::new(x, y, width, height))
}

fn parse_brush(value: &str) -> Result<BrushSpec, String> {
    let mut points = Vec::new();
    for raw_point in value.split(';') {
        let raw_point = raw_point.trim();
        if raw_point.is_empty() {
            continue;
        }
        let coords: Vec<&str> = raw_point.split(',').map(str::trim).collect();
        if coords.len() != 2 {
            return Err(format!(
                "invalid brush point '{raw_point}': expected X,Y with two numbers"
            ));
        }
        let x = coords[0]
            .parse::<f32>()
            .map_err(|_| format!("invalid brush x '{}': expected a number", coords[0]))?;
        let y = coords[1]
            .parse::<f32>()
            .map_err(|_| format!("invalid brush y '{}': expected a number", coords[1]))?;
        if !x.is_finite() || !y.is_finite() {
            return Err(format!(
                "invalid brush point '{raw_point}': coordinates must be finite"
            ));
        }
        points.push(Point::new(x, y));
    }
    if points.is_empty() {
        return Err("invalid brush: at least one X,Y point is required".to_string());
    }
    Ok(BrushSpec(points))
}

fn input_error(message: impl Into<String>) -> Box<dyn Error> {
    Box::new(io::Error::new(io::ErrorKind::InvalidInput, message.into()))
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = match cli.command {
        Commands::Apply(args) => run_apply(args),
        Commands::Demo(args) => run_demo(args),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run_apply(args: ApplyArgs) -> CliResult {
    if args.rects.is_empty() && args.brushes.is_empty() {
        return Err(input_error(
            "at least one --rect or --brush region must be specified",
        ));
    }

    let base_config = MosaicConfig {
        block_size: args.block_size,
        mode: args.mode.into(),
        charset: args.charset.into(),
        padding: args.padding,
        density: args.density,
        session_seed: None,
    };
    base_config.validate()?;
    if !args.brushes.is_empty() && (!args.brush_radius.is_finite() || args.brush_radius <= 0.0) {
        return Err(input_error(format!(
            "invalid --brush-radius {}: must be finite and greater than zero",
            args.brush_radius
        )));
    }

    let original = image::open(&args.input)
        .map_err(|error| {
            input_error(format!(
                "failed to open '{}': {error}",
                args.input.display()
            ))
        })?
        .to_rgba8();
    let operations = build_operations(&args.rects, &args.brushes, args.brush_radius);
    let anti_config = MosaicConfig {
        mode: MosaicMode::AntiDepixText,
        ..base_config.clone()
    };

    let output = apply_operations(&original, &operations, &base_config)?;

    let replaced = if args.save_replaced.is_some() || args.compare.is_some() {
        Some(replace_operations(&original, &operations, &anti_config)?)
    } else {
        None
    };

    if let (Some(path), Some(replaced)) = (&args.save_replaced, &replaced) {
        save_image(replaced, path)?;
    }

    if let Some(compare_path) = &args.compare {
        let traditional_config = MosaicConfig {
            mode: MosaicMode::Traditional,
            ..base_config.clone()
        };
        let traditional = apply_operations(&original, &operations, &traditional_config)?;
        let anti = if args.mode == ModeArg::AntiDepix {
            output.clone()
        } else {
            apply_operations(&original, &operations, &anti_config)?
        };
        let replaced = replaced.as_ref().ok_or_else(|| {
            input_error("internal error: replaced image was not generated for --compare")
        })?;
        let comparison = make_comparison(&original, replaced, &traditional, &anti);
        save_image(&comparison, compare_path)?;
    }

    save_image(&output, &args.output)?;
    Ok(())
}

#[derive(Debug, Clone)]
enum Operation {
    Rect(Rect),
    Brush { points: Vec<Point>, radius: f32 },
}

fn build_operations(rects: &[Rect], brushes: &[BrushSpec], radius: f32) -> Vec<Operation> {
    let mut operations = Vec::with_capacity(rects.len() + brushes.len());
    operations.extend(rects.iter().copied().map(Operation::Rect));
    operations.extend(brushes.iter().cloned().map(|spec| Operation::Brush {
        points: spec.0,
        radius,
    }));
    operations
}

fn apply_operations(
    original: &RgbaImage,
    operations: &[Operation],
    config: &MosaicConfig,
) -> Result<RgbaImage, Box<dyn Error>> {
    let mut output = original.clone();
    let (width, height) = (output.width(), output.height());
    {
        let data: &mut [u8] = &mut output;
        let mut view = RgbaImageMut::new(data, width, height)?;
        for operation in operations {
            match operation {
                Operation::Rect(rect) => apply_rect(&mut view, *rect, config)?,
                Operation::Brush { points, radius } => {
                    apply_brush(&mut view, points, *radius, config)?
                }
            }
        }
    }
    Ok(output)
}

fn replace_operations(
    original: &RgbaImage,
    operations: &[Operation],
    config: &MosaicConfig,
) -> Result<RgbaImage, Box<dyn Error>> {
    let mut output = original.clone();
    let (width, height) = (output.width(), output.height());
    {
        let data: &mut [u8] = &mut output;
        let mut view = RgbaImageMut::new(data, width, height)?;
        for operation in operations {
            match operation {
                Operation::Rect(rect) => replace_rect_only(&mut view, *rect, config)?,
                Operation::Brush { points, radius } => {
                    let mask = Mask::from_brush_strokes(width, height, points, *radius);
                    replace_mask_only(&mut view, &mask, config)?;
                }
            }
        }
    }
    Ok(output)
}

fn save_image(image: &RgbaImage, path: &Path) -> CliResult {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    image
        .save(path)
        .map_err(|error| input_error(format!("failed to save '{}': {error}", path.display())))?;
    Ok(())
}

fn make_comparison(
    original: &RgbaImage,
    replaced: &RgbaImage,
    traditional: &RgbaImage,
    anti: &RgbaImage,
) -> RgbaImage {
    let (width, height) = (original.width(), original.height());
    let mut canvas = RgbaImage::from_pixel(width * 2, height * 2, Rgba([255, 255, 255, 255]));
    image::imageops::replace(&mut canvas, original, 0, 0);
    image::imageops::replace(&mut canvas, replaced, i64::from(width), 0);
    image::imageops::replace(&mut canvas, traditional, 0, i64::from(height));
    image::imageops::replace(&mut canvas, anti, i64::from(width), i64::from(height));
    canvas
}

// ---------------------------------------------------------------------------
// Demo scene rendering
// ---------------------------------------------------------------------------

fn run_demo(args: DemoArgs) -> CliResult {
    if args.block_size < MosaicConfig::MIN_BLOCK_SIZE {
        return Err(input_error(format!(
            "invalid --block-size {}: must be at least {}",
            args.block_size,
            MosaicConfig::MIN_BLOCK_SIZE
        )));
    }

    let anti_config = demo_base_config(args.block_size);
    let traditional_config = MosaicConfig {
        mode: MosaicMode::Traditional,
        ..anti_config.clone()
    };

    let (original, operations) = synthesize_demo_scene();
    let replaced = run_demo_operations(&original, &operations, &anti_config, true)?;
    let traditional = run_demo_operations(&original, &operations, &traditional_config, false)?;
    let anti = run_demo_operations(&original, &operations, &anti_config, false)?;
    let comparison = make_comparison(&original, &replaced, &traditional, &anti);

    fs::create_dir_all(&args.output_dir)?;
    let outputs = [
        ("original.png", &original),
        ("replaced_text.png", &replaced),
        ("traditional_mosaic.png", &traditional),
        ("antidepix_mosaic.png", &anti),
        ("compare_2x2.png", &comparison),
    ];
    for (name, image) in outputs {
        save_image(image, &args.output_dir.join(name))?;
    }

    println!("Demo images written to {}:", args.output_dir.display());
    for (name, image) in outputs {
        println!("  {name} ({}x{})", image.width(), image.height());
    }
    Ok(())
}

fn demo_base_config(block_size: u32) -> MosaicConfig {
    MosaicConfig {
        block_size,
        mode: MosaicMode::AntiDepixText,
        charset: Charset::Mixed,
        padding: 2,
        density: 1.0,
        session_seed: Some([0x5A; 32]),
    }
}

/// Derive a distinct deterministic seed per demo region so fields sharing one base demo
/// seed still receive different meaningless text (interactive use normally passes
/// `session_seed: None`, which draws a fresh OS seed per operation).
fn derive_region_seed(base_seed: Option<[u8; 32]>, index: usize) -> Option<[u8; 32]> {
    base_seed.map(|seed| {
        let mut derived = seed;
        let delta = ((index as u8).wrapping_mul(0x9D)).wrapping_add(0x3B);
        for (position, byte) in derived.iter_mut().enumerate() {
            *byte = byte
                .wrapping_add(delta)
                .wrapping_add((position as u8).wrapping_mul(0x1F));
        }
        derived
    })
}

fn run_demo_operations(
    original: &RgbaImage,
    operations: &[Operation],
    base_config: &MosaicConfig,
    replace_only: bool,
) -> Result<RgbaImage, Box<dyn Error>> {
    let mut output = original.clone();
    let (width, height) = (output.width(), output.height());
    {
        let data: &mut [u8] = &mut output;
        let mut view = RgbaImageMut::new(data, width, height)?;
        for (index, operation) in operations.iter().enumerate() {
            let config = MosaicConfig {
                session_seed: derive_region_seed(base_config.session_seed, index),
                ..base_config.clone()
            };
            match (replace_only, operation) {
                (true, Operation::Rect(rect)) => replace_rect_only(&mut view, *rect, &config)?,
                (false, Operation::Rect(rect)) => apply_rect(&mut view, *rect, &config)?,
                (true, Operation::Brush { points, radius }) => {
                    let mask = Mask::from_brush_strokes(width, height, points, *radius);
                    replace_mask_only(&mut view, &mask, &config)?;
                }
                (false, Operation::Brush { points, radius }) => {
                    apply_brush(&mut view, points, *radius, &config)?;
                }
            }
        }
    }
    Ok(output)
}

fn synthesize_demo_scene() -> (RgbaImage, Vec<Operation>) {
    let width = 960_u32;
    let height = 540_u32;
    let mut image = RgbaImage::new(width, height);

    // Soft cool gradient background with two translucent blobs.
    {
        let data: &mut [u8] = &mut image;
        let mut y = 0_u32;
        while y < height {
            let t = y as f32 / (height - 1) as f32;
            let r = (240.0 - 12.0 * t).round() as u8;
            let g = (245.0 - 10.0 * t).round() as u8;
            let b = (251.0 - 7.0 * t).round() as u8;
            let mut x = 0_u32;
            while x < width {
                let index = ((y * width + x) * 4) as usize;
                data[index..index + 4].copy_from_slice(&[r, g, b, 255]);
                x += 1;
            }
            y += 1;
        }
    }
    fill_circle(&mut image, 895.0, 18.0, 190.0, [191, 219, 254, 55]);
    fill_circle(&mut image, 28.0, 530.0, 170.0, [196, 208, 254, 46]);

    // Window chrome.
    fill_rounded_rect(
        &mut image,
        24.0,
        14.0,
        912.0,
        34.0,
        12.0,
        [255, 255, 255, 225],
    );
    stroke_rounded_rect(
        &mut image,
        24.0,
        14.0,
        912.0,
        34.0,
        12.0,
        1.0,
        [214, 223, 235, 255],
    );
    fill_circle(&mut image, 46.0, 31.0, 4.5, [255, 95, 87, 255]);
    fill_circle(&mut image, 62.0, 31.0, 4.5, [254, 188, 46, 255]);
    fill_circle(&mut image, 78.0, 31.0, 4.5, [40, 200, 64, 255]);
    let title = "SafeChat - Account Console";
    let title_x = (960.0 - measure_text(title, 13.0)) * 0.5;
    draw_label(&mut image, title_x, 24.5, title, 13.0, [100, 116, 139, 255]);

    // Light account card.
    fill_rounded_rect(&mut image, 31.0, 68.0, 546.0, 448.0, 22.0, [15, 23, 42, 16]);
    fill_rounded_rect(&mut image, 34.0, 66.0, 540.0, 446.0, 20.0, [15, 23, 42, 22]);
    fill_rounded_rect(
        &mut image,
        36.0,
        62.0,
        536.0,
        448.0,
        18.0,
        [255, 255, 255, 255],
    );
    stroke_rounded_rect(
        &mut image,
        36.0,
        62.0,
        536.0,
        448.0,
        18.0,
        1.0,
        [222, 229, 239, 255],
    );

    draw_label(
        &mut image,
        64.0,
        85.0,
        "Account & Security",
        24.0,
        [15, 23, 42, 255],
    );
    draw_label(
        &mut image,
        64.4,
        85.0,
        "Account & Security",
        24.0,
        [15, 23, 42, 255],
    );
    draw_label(
        &mut image,
        64.0,
        119.0,
        "Manage your profile credentials and workspace access.",
        12.0,
        [116, 130, 150, 255],
    );

    fill_rounded_rect(
        &mut image,
        450.0,
        90.0,
        94.0,
        27.0,
        13.5,
        [220, 252, 231, 255],
    );
    stroke_rounded_rect(
        &mut image,
        450.0,
        90.0,
        94.0,
        27.0,
        13.5,
        1.0,
        [187, 247, 208, 255],
    );
    fill_circle(&mut image, 466.0, 103.5, 3.2, [34, 197, 94, 255]);
    draw_label(
        &mut image,
        475.0,
        96.5,
        "Protected",
        12.0,
        [21, 128, 61, 255],
    );

    fill_rect(&mut image, 64.0, 141.0, 480.0, 1.0, [229, 235, 243, 255]);

    draw_label(
        &mut image,
        64.0,
        153.0,
        "Password",
        12.0,
        [100, 116, 139, 255],
    );
    draw_field(&mut image, 64.0, 171.0, 480.0, 42.0);
    draw_label(
        &mut image,
        80.0,
        183.0,
        "Password: P@ssw0rd!2026",
        18.0,
        [17, 24, 39, 255],
    );

    draw_label(&mut image, 64.0, 225.0, "Phone", 12.0, [100, 116, 139, 255]);
    draw_field(&mut image, 64.0, 243.0, 480.0, 42.0);
    draw_label(
        &mut image,
        80.0,
        255.0,
        "Phone: 138-0013-8000",
        18.0,
        [17, 24, 39, 255],
    );

    draw_label(
        &mut image,
        64.0,
        297.0,
        "API Token",
        12.0,
        [100, 116, 139, 255],
    );
    draw_field(&mut image, 64.0, 315.0, 480.0, 42.0);
    draw_label(
        &mut image,
        80.0,
        327.0,
        "Token: sk-live-98765432",
        18.0,
        [17, 24, 39, 255],
    );

    draw_label(
        &mut image,
        64.0,
        369.0,
        "Recovery Phrase",
        12.0,
        [100, 116, 139, 255],
    );
    draw_field(&mut image, 64.0, 387.0, 480.0, 42.0);
    draw_label(
        &mut image,
        80.0,
        399.0,
        "Recovery: ALPHA-7F3C-92KD",
        18.0,
        [17, 24, 39, 255],
    );

    draw_label(
        &mut image,
        64.0,
        462.0,
        "Masked fields become random text before block mosaic is applied.",
        11.5,
        [148, 163, 184, 255],
    );

    // Dark terminal panel.
    fill_rounded_rect(
        &mut image,
        591.0,
        68.0,
        338.0,
        274.0,
        21.0,
        [15, 23, 42, 24],
    );
    fill_rounded_rect(
        &mut image,
        594.0,
        66.0,
        332.0,
        270.0,
        18.0,
        [15, 23, 42, 28],
    );
    fill_rounded_rect(
        &mut image,
        596.0,
        64.0,
        328.0,
        270.0,
        16.0,
        [15, 23, 42, 255],
    );
    stroke_rounded_rect(
        &mut image,
        596.0,
        64.0,
        328.0,
        270.0,
        16.0,
        1.0,
        [40, 52, 73, 255],
    );
    fill_circle(&mut image, 616.0, 84.0, 3.5, [248, 113, 113, 255]);
    fill_circle(&mut image, 630.0, 84.0, 3.5, [251, 191, 36, 255]);
    fill_circle(&mut image, 644.0, 84.0, 3.5, [74, 222, 128, 255]);
    draw_label(
        &mut image,
        664.0,
        77.0,
        "prod-terminal",
        12.0,
        [148, 163, 184, 255],
    );
    fill_rect(&mut image, 612.0, 98.0, 296.0, 1.0, [30, 41, 59, 255]);

    draw_label(
        &mut image,
        616.0,
        114.0,
        "$ safemosaic auth --env prod",
        13.0,
        [147, 197, 253, 255],
    );
    draw_label(
        &mut image,
        616.0,
        138.0,
        "user: admin@acme.io",
        13.0,
        [203, 213, 225, 255],
    );
    draw_label(
        &mut image,
        616.0,
        162.0,
        "api_key: sk-prod-7f3a9c2e41d8",
        13.0,
        [251, 191, 36, 255],
    );
    draw_label(
        &mut image,
        616.0,
        186.0,
        "region: ap-shanghai",
        13.0,
        [203, 213, 225, 255],
    );
    draw_label(
        &mut image,
        616.0,
        210.0,
        "status: authenticated [ok]",
        13.0,
        [134, 239, 172, 255],
    );
    draw_label(
        &mut image,
        616.0,
        234.0,
        "backup: BK-2048-XYZZY",
        13.0,
        [240, 171, 252, 255],
    );
    draw_label(&mut image, 616.0, 258.0, "$ _", 13.0, [147, 197, 253, 255]);
    draw_label(
        &mut image,
        616.0,
        288.0,
        "session expires in 00:59:59",
        11.5,
        [100, 116, 139, 255],
    );

    // Feature card below the terminal.
    fill_rounded_rect(
        &mut image,
        591.0,
        357.0,
        338.0,
        159.0,
        21.0,
        [15, 23, 42, 18],
    );
    fill_rounded_rect(
        &mut image,
        594.0,
        355.0,
        332.0,
        157.0,
        19.0,
        [15, 23, 42, 24],
    );
    fill_rounded_rect(
        &mut image,
        596.0,
        352.0,
        328.0,
        156.0,
        16.0,
        [255, 255, 255, 255],
    );
    stroke_rounded_rect(
        &mut image,
        596.0,
        352.0,
        328.0,
        156.0,
        16.0,
        1.0,
        [222, 229, 239, 255],
    );
    fill_rounded_rect(&mut image, 616.0, 372.0, 4.0, 18.0, 2.0, [37, 99, 235, 255]);
    draw_label(
        &mut image,
        629.0,
        368.0,
        "Anti-Depix Engine",
        17.0,
        [15, 23, 42, 255],
    );
    draw_label(
        &mut image,
        629.3,
        368.0,
        "Anti-Depix Engine",
        17.0,
        [15, 23, 42, 255],
    );
    draw_label(
        &mut image,
        616.0,
        404.0,
        "1. Boundary-only background erase",
        12.5,
        [71, 85, 105, 255],
    );
    draw_label(
        &mut image,
        616.0,
        426.0,
        "2. CSPRNG meaningless gibberish text",
        12.5,
        [71, 85, 105, 255],
    );
    draw_label(
        &mut image,
        616.0,
        448.0,
        "3. Block mosaic over replaced content",
        12.5,
        [71, 85, 105, 255],
    );
    draw_label(
        &mut image,
        616.0,
        477.0,
        "Zero original interior pixels retained",
        11.5,
        [37, 99, 235, 255],
    );

    // Regions to protect. Rects cover the first three fields and the terminal API key;
    // one wavy brush stroke covers the recovery phrase.
    let recovery_brush = vec![
        Point::new(90.0, 408.0),
        Point::new(130.0, 406.0),
        Point::new(170.0, 410.0),
        Point::new(210.0, 406.0),
        Point::new(250.0, 410.0),
        Point::new(290.0, 406.0),
        Point::new(330.0, 410.0),
        Point::new(368.0, 407.0),
        Point::new(394.0, 408.0),
    ];
    let operations = vec![
        Operation::Rect(Rect::new(74, 177, 300, 30)),
        Operation::Rect(Rect::new(74, 249, 252, 30)),
        Operation::Rect(Rect::new(74, 321, 300, 30)),
        Operation::Brush {
            points: recovery_brush,
            radius: 16.5,
        },
        Operation::Rect(Rect::new(610, 157, 266, 24)),
    ];

    (image, operations)
}

fn draw_field(image: &mut RgbaImage, x: f32, y: f32, w: f32, h: f32) {
    fill_rounded_rect(image, x, y, w, h, 10.0, [247, 249, 252, 255]);
    stroke_rounded_rect(image, x, y, w, h, 10.0, 1.0, [220, 228, 238, 255]);
}

fn draw_label(image: &mut RgbaImage, x: f32, y: f32, text: &str, font_size: f32, color: [u8; 4]) {
    let (width, height) = (image.width(), image.height());
    let data: &mut [u8] = image;
    if let Ok(mut view) = RgbaImageMut::new(data, width, height) {
        let _ = draw_text(&mut view, x, y, text, font_size, color);
    }
}

fn blend_pixel(dst: &mut [u8], color: [u8; 4], coverage: f32) {
    let alpha = (f32::from(color[3]) / 255.0 * coverage).clamp(0.0, 1.0);
    if alpha <= 0.0 {
        return;
    }
    let inv = 1.0 - alpha;
    dst[0] = (f32::from(dst[0]) * inv + f32::from(color[0]) * alpha)
        .round()
        .clamp(0.0, 255.0) as u8;
    dst[1] = (f32::from(dst[1]) * inv + f32::from(color[1]) * alpha)
        .round()
        .clamp(0.0, 255.0) as u8;
    dst[2] = (f32::from(dst[2]) * inv + f32::from(color[2]) * alpha)
        .round()
        .clamp(0.0, 255.0) as u8;
    dst[3] = 255;
}

fn rounded_rect_sdf(px: f32, py: f32, x: f32, y: f32, w: f32, h: f32, radius: f32) -> f32 {
    let half_w = w * 0.5;
    let half_h = h * 0.5;
    let r = radius.min(half_w).min(half_h).max(0.0);
    let qx = (px - (x + half_w)).abs() - (half_w - r);
    let qy = (py - (y + half_h)).abs() - (half_h - r);
    let outside_x = qx.max(0.0);
    let outside_y = qy.max(0.0);
    (outside_x * outside_x + outside_y * outside_y).sqrt() + qx.max(qy).min(0.0) - r
}

#[allow(clippy::too_many_arguments)]
fn fill_rounded_rect(
    image: &mut RgbaImage,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    color: [u8; 4],
) {
    let img_w = image.width() as i32;
    let img_h = image.height() as i32;
    let start_x = ((x.floor() as i32) - 1).max(0);
    let start_y = ((y.floor() as i32) - 1).max(0);
    let end_x = ((x + w).ceil() as i32 + 1).min(img_w - 1);
    let end_y = ((y + h).ceil() as i32 + 1).min(img_h - 1);
    if start_x > end_x || start_y > end_y {
        return;
    }
    let width = image.width();
    let data: &mut [u8] = image;
    let mut py = start_y;
    while py <= end_y {
        let mut px = start_x;
        while px <= end_x {
            let coverage = (0.5
                - rounded_rect_sdf(px as f32 + 0.5, py as f32 + 0.5, x, y, w, h, radius))
            .clamp(0.0, 1.0);
            if coverage > 0.0 {
                let index = ((py as u32 * width) + px as u32) as usize * 4;
                blend_pixel(&mut data[index..index + 4], color, coverage);
            }
            px += 1;
        }
        py += 1;
    }
}

#[allow(clippy::too_many_arguments)]
fn stroke_rounded_rect(
    image: &mut RgbaImage,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    thickness: f32,
    color: [u8; 4],
) {
    let img_w = image.width() as i32;
    let img_h = image.height() as i32;
    let start_x = ((x.floor() as i32) - 2).max(0);
    let start_y = ((y.floor() as i32) - 2).max(0);
    let end_x = ((x + w).ceil() as i32 + 2).min(img_w - 1);
    let end_y = ((y + h).ceil() as i32 + 2).min(img_h - 1);
    if start_x > end_x || start_y > end_y {
        return;
    }
    let width = image.width();
    let data: &mut [u8] = image;
    let half = thickness * 0.5;
    let mut py = start_y;
    while py <= end_y {
        let mut px = start_x;
        while px <= end_x {
            let distance =
                rounded_rect_sdf(px as f32 + 0.5, py as f32 + 0.5, x, y, w, h, radius).abs();
            let coverage = (half + 0.5 - distance).clamp(0.0, 1.0);
            if coverage > 0.0 {
                let index = ((py as u32 * width) + px as u32) as usize * 4;
                blend_pixel(&mut data[index..index + 4], color, coverage);
            }
            px += 1;
        }
        py += 1;
    }
}

fn fill_rect(image: &mut RgbaImage, x: f32, y: f32, w: f32, h: f32, color: [u8; 4]) {
    let img_w = image.width() as i32;
    let img_h = image.height() as i32;
    let start_x = (x.floor() as i32).clamp(0, img_w - 1);
    let start_y = (y.floor() as i32).clamp(0, img_h - 1);
    let end_x = ((x + w).ceil() as i32 - 1).clamp(0, img_w - 1);
    let end_y = ((y + h).ceil() as i32 - 1).clamp(0, img_h - 1);
    let width = image.width();
    let data: &mut [u8] = image;
    let mut py = start_y;
    while py <= end_y {
        let mut px = start_x;
        while px <= end_x {
            let index = ((py as u32 * width) + px as u32) as usize * 4;
            blend_pixel(&mut data[index..index + 4], color, 1.0);
            px += 1;
        }
        py += 1;
    }
}

fn fill_circle(image: &mut RgbaImage, cx: f32, cy: f32, radius: f32, color: [u8; 4]) {
    let img_w = image.width() as i32;
    let img_h = image.height() as i32;
    let start_x = ((cx - radius).floor() as i32 - 1).max(0);
    let start_y = ((cy - radius).floor() as i32 - 1).max(0);
    let end_x = ((cx + radius).ceil() as i32 + 1).min(img_w - 1);
    let end_y = ((cy + radius).ceil() as i32 + 1).min(img_h - 1);
    if start_x > end_x || start_y > end_y {
        return;
    }
    let width = image.width();
    let data: &mut [u8] = image;
    let mut py = start_y;
    while py <= end_y {
        let mut px = start_x;
        while px <= end_x {
            let dx = px as f32 + 0.5 - cx;
            let dy = py as f32 + 0.5 - cy;
            let coverage = (radius + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
            if coverage > 0.0 {
                let index = ((py as u32 * width) + px as u32) as usize * 4;
                blend_pixel(&mut data[index..index + 4], color, coverage);
            }
            px += 1;
        }
        py += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_and_brush_parsers_validate_inputs() {
        assert_eq!(
            parse_rect("10, 20, 30, 40").expect("valid rect"),
            Rect::new(10, 20, 30, 40)
        );
        assert!(parse_rect("1,2,3").is_err());
        assert!(parse_rect("a,2,3,4").is_err());
        assert!(parse_rect("-1,2,3,4").is_err());

        let brush = parse_brush("10,20; 30.5,40.5;").expect("valid brush");
        assert_eq!(brush.0.len(), 2);
        assert!((brush.0[1].x - 30.5).abs() < 1.0e-6);
        assert!(parse_brush("").is_err());
        assert!(parse_brush("10,20;bad").is_err());
        assert!(parse_brush("NaN,20").is_err());
    }

    #[test]
    fn demo_scene_is_960x540_with_rect_and_brush_operations() {
        let (image, operations) = synthesize_demo_scene();
        assert_eq!(image.dimensions(), (960, 540));
        assert!(operations
            .iter()
            .any(|operation| matches!(operation, Operation::Rect(_))));
        assert!(operations
            .iter()
            .any(|operation| matches!(operation, Operation::Brush { .. })));
    }

    #[test]
    fn demo_pipeline_changes_masked_fields_only() {
        let (original, operations) = synthesize_demo_scene();
        let config = demo_base_config(10);
        let replaced = run_demo_operations(&original, &operations, &config, true)
            .expect("replacement pipeline succeeds");
        assert_ne!(replaced.as_raw(), original.as_raw());

        // The window title area is outside every selection and must be byte-identical.
        let title_index = (31 * original.width() + 300) as usize * 4;
        assert_eq!(
            &replaced.as_raw()[title_index..title_index + 4],
            &original.as_raw()[title_index..title_index + 4]
        );

        // The password field is selected by the first rect and must change substantially.
        let mut changed = 0usize;
        for y in 177..207 {
            for x in 74..374 {
                let index = (y * original.width() + x) as usize * 4;
                if replaced.as_raw()[index..index + 4] != original.as_raw()[index..index + 4] {
                    changed += 1;
                }
            }
        }
        assert!(changed > 1000, "password field should be replaced");
    }

    #[test]
    fn region_seed_derivation_is_deterministic_and_distinct() {
        let base = Some([0x5A; 32]);
        assert_eq!(derive_region_seed(base, 0), derive_region_seed(base, 0));
        assert_ne!(derive_region_seed(base, 1), derive_region_seed(base, 2));
        assert_eq!(derive_region_seed(None, 3), None);
    }
}
