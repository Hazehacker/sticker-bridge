use clap::{Parser, Subcommand, ValueEnum};
use fs2::FileExt;
use image::{
    AnimationDecoder, Delay, DynamicImage, Frame, ImageFormat, Rgba, RgbaImage,
    codecs::{gif::GifDecoder, gif::GifEncoder, webp::WebPDecoder},
};
use macos_ax_client::{Automation, AxClient, AxCommand, ImportError, WeChatProfile, import_one};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    env, fs,
    io::{BufReader, Cursor, Read, Seek, SeekFrom, Write},
    path::{Component, Path, PathBuf},
};
use sticker_core::{MediaFingerprint, fingerprint_bytes};
use sticker_job::{BatchAutomation, JobRunner, JobStore, NewItem};
use sticker_scan::{ScannedAsset, discover_qq_personal_emoji, scan_media_tree};
use uuid::Uuid;
use webp_animation::prelude::Encoder;

const CANDIDATE_MAX_DIMENSION: u32 = 64;
const CANDIDATE_MAX_BYTES: usize = 4_096;
const REPORT_MARKER: &str = "<!-- sticker-poc-report schema=1 sanitized=true -->\n";
const DIGIT_FONT: [[u8; 5]; 10] = [
    [0b111, 0b101, 0b101, 0b101, 0b111],
    [0b010, 0b110, 0b010, 0b010, 0b111],
    [0b111, 0b001, 0b111, 0b100, 0b111],
    [0b111, 0b001, 0b111, 0b001, 0b111],
    [0b101, 0b101, 0b111, 0b001, 0b001],
    [0b111, 0b100, 0b111, 0b001, 0b111],
    [0b111, 0b100, 0b111, 0b101, 0b111],
    [0b111, 0b001, 0b001, 0b001, 0b001],
    [0b111, 0b101, 0b111, 0b101, 0b111],
    [0b111, 0b101, 0b111, 0b001, 0b111],
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum FixtureKind {
    OpaquePng,
    TransparentPng,
    AnimatedGif,
    AnimatedWebp,
    StaticWebp { transparent: bool },
    Duplicate,
    Corrupt,
    CandidateDimension,
    CandidateBytes,
}

#[derive(Clone, Copy)]
struct FixtureSpec {
    directory: &'static str,
    name: &'static str,
    class: &'static str,
    index: usize,
    kind: FixtureKind,
}

macro_rules! fixture {
    ($directory:literal, $name:literal, $class:literal, $index:literal, $kind:expr) => {
        FixtureSpec {
            directory: $directory,
            name: $name,
            class: $class,
            index: $index,
            kind: $kind,
        }
    };
}

const FIXTURE_CONTRACT: [FixtureSpec; 34] = [
    fixture!(
        "importable",
        "opaque-00.png",
        "unique_valid",
        0,
        FixtureKind::OpaquePng
    ),
    fixture!(
        "importable",
        "opaque-01.png",
        "unique_valid",
        1,
        FixtureKind::OpaquePng
    ),
    fixture!(
        "importable",
        "opaque-02.png",
        "unique_valid",
        2,
        FixtureKind::OpaquePng
    ),
    fixture!(
        "importable",
        "opaque-03.png",
        "unique_valid",
        3,
        FixtureKind::OpaquePng
    ),
    fixture!(
        "importable",
        "opaque-04.png",
        "unique_valid",
        4,
        FixtureKind::OpaquePng
    ),
    fixture!(
        "importable",
        "opaque-05.png",
        "unique_valid",
        5,
        FixtureKind::OpaquePng
    ),
    fixture!(
        "importable",
        "opaque-06.png",
        "unique_valid",
        6,
        FixtureKind::OpaquePng
    ),
    fixture!(
        "importable",
        "opaque-07.png",
        "unique_valid",
        7,
        FixtureKind::OpaquePng
    ),
    fixture!(
        "importable",
        "opaque-08.png",
        "unique_valid",
        8,
        FixtureKind::OpaquePng
    ),
    fixture!(
        "importable",
        "opaque-09.png",
        "unique_valid",
        9,
        FixtureKind::OpaquePng
    ),
    fixture!(
        "importable",
        "transparent-10.png",
        "unique_valid",
        10,
        FixtureKind::TransparentPng
    ),
    fixture!(
        "importable",
        "transparent-11.png",
        "unique_valid",
        11,
        FixtureKind::TransparentPng
    ),
    fixture!(
        "importable",
        "transparent-12.png",
        "unique_valid",
        12,
        FixtureKind::TransparentPng
    ),
    fixture!(
        "importable",
        "transparent-13.png",
        "unique_valid",
        13,
        FixtureKind::TransparentPng
    ),
    fixture!(
        "importable",
        "transparent-14.png",
        "unique_valid",
        14,
        FixtureKind::TransparentPng
    ),
    fixture!(
        "importable",
        "transparent-15.png",
        "unique_valid",
        15,
        FixtureKind::TransparentPng
    ),
    fixture!(
        "importable",
        "animated-16.gif",
        "unique_valid",
        16,
        FixtureKind::AnimatedGif
    ),
    fixture!(
        "importable",
        "animated-17.gif",
        "unique_valid",
        17,
        FixtureKind::AnimatedGif
    ),
    fixture!(
        "importable",
        "animated-18.gif",
        "unique_valid",
        18,
        FixtureKind::AnimatedGif
    ),
    fixture!(
        "importable",
        "animated-19.gif",
        "unique_valid",
        19,
        FixtureKind::AnimatedGif
    ),
    fixture!(
        "importable",
        "animated-20.gif",
        "unique_valid",
        20,
        FixtureKind::AnimatedGif
    ),
    fixture!(
        "importable",
        "animated-21.gif",
        "unique_valid",
        21,
        FixtureKind::AnimatedGif
    ),
    fixture!(
        "importable",
        "animated-22.webp",
        "unique_valid",
        22,
        FixtureKind::AnimatedWebp
    ),
    fixture!(
        "importable",
        "animated-23.webp",
        "unique_valid",
        23,
        FixtureKind::AnimatedWebp
    ),
    fixture!(
        "importable",
        "animated-24.webp",
        "unique_valid",
        24,
        FixtureKind::AnimatedWebp
    ),
    fixture!(
        "importable",
        "animated-25.webp",
        "unique_valid",
        25,
        FixtureKind::AnimatedWebp
    ),
    fixture!(
        "importable",
        "static-26.webp",
        "unique_valid",
        26,
        FixtureKind::StaticWebp { transparent: true }
    ),
    fixture!(
        "importable",
        "static-27.webp",
        "unique_valid",
        27,
        FixtureKind::StaticWebp { transparent: false }
    ),
    fixture!(
        "importable",
        "static-28.webp",
        "unique_valid",
        28,
        FixtureKind::StaticWebp { transparent: true }
    ),
    fixture!(
        "importable",
        "static-29.webp",
        "unique_valid",
        29,
        FixtureKind::StaticWebp { transparent: false }
    ),
    fixture!(
        "duplicate",
        "duplicate-of-opaque-00.png",
        "strict_duplicate",
        0,
        FixtureKind::Duplicate
    ),
    fixture!("corrupt", "corrupt.png", "corrupt", 0, FixtureKind::Corrupt),
    fixture!(
        "candidate-oversize",
        "candidate-dimension-over.png",
        "candidate_oversize",
        30,
        FixtureKind::CandidateDimension
    ),
    fixture!(
        "candidate-oversize",
        "candidate-bytes-over.gif",
        "candidate_oversize",
        31,
        FixtureKind::CandidateBytes
    ),
];

#[derive(Parser)]
#[command(name = "sticker-poc", disable_help_subcommand = true)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    GenerateFixtures {
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        valid_count: usize,
    },
    PreflightFixtures {
        #[arg(long)]
        input: PathBuf,
    },
    QqScan {
        #[arg(long)]
        root: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    WechatSnapshot {
        #[arg(long)]
        root: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    ProfileCheck {
        #[arg(long)]
        profile: PathBuf,
        #[arg(long, value_enum, default_value_t = ProfileStage::Ready)]
        stage: ProfileStage,
    },
    RunBatch {
        #[arg(long)]
        qq_root: PathBuf,
        #[arg(long)]
        source_snapshot: PathBuf,
        #[arg(long)]
        wechat_root: PathBuf,
        #[arg(long)]
        profile: PathBuf,
        #[arg(long)]
        db: PathBuf,
        #[arg(long)]
        stop_after: Option<usize>,
    },
    Resume {
        #[arg(long)]
        qq_root: PathBuf,
        #[arg(long)]
        wechat_root: PathBuf,
        #[arg(long)]
        profile: PathBuf,
        #[arg(long)]
        db: PathBuf,
    },
    Report {
        #[arg(long)]
        db: PathBuf,
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        sanitized: bool,
        #[arg(long)]
        force: bool,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum ProfileStage {
    Ready,
    File,
    Confirm,
    Completion,
}

#[derive(Debug)]
struct CliError(&'static str);

struct JobLock {
    _file: fs::File,
}

struct JobAssets {
    staged: PathBuf,
    snapshots: PathBuf,
}

type CliResult<T> = Result<T, CliError>;

fn main() {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => {
            let code = if error.use_stderr() {
                "E_INVALID_ARGS"
            } else {
                "E_HELP"
            };
            eprintln!("{code}");
            std::process::exit(if error.use_stderr() { 2 } else { 0 });
        }
    };
    if let Err(error) = execute(cli.command) {
        eprintln!("{}", error.0);
        std::process::exit(1);
    }
}

fn execute(command: Command) -> CliResult<()> {
    match command {
        Command::GenerateFixtures {
            output,
            valid_count,
        } => generate_fixtures(&output, valid_count),
        Command::PreflightFixtures { input } => preflight_fixtures(&input),
        Command::QqScan { root, output } => write_scan(&root, &output, true),
        Command::WechatSnapshot { root, output } => write_scan(&root, &output, false),
        Command::ProfileCheck { profile, stage } => profile_check(&profile, stage).map(|_| ()),
        Command::RunBatch {
            qq_root,
            source_snapshot,
            wechat_root,
            profile,
            db,
            stop_after,
        } => run_batch(
            &qq_root,
            &source_snapshot,
            &wechat_root,
            &profile,
            &db,
            stop_after,
        ),
        Command::Resume {
            qq_root,
            wechat_root,
            profile,
            db,
        } => resume_batch(&qq_root, &wechat_root, &profile, &db),
        Command::Report {
            db,
            output,
            sanitized,
            force,
        } => report(&db, &output, sanitized, force),
    }
}

#[derive(Serialize, Deserialize)]
struct Manifest {
    fixture_thresholds_are_candidate_only: bool,
    candidate_max_dimension: u32,
    candidate_max_bytes: usize,
    unique_valid: usize,
    strict_duplicate_groups: usize,
    corrupt: usize,
    candidate_oversize: usize,
    files: Vec<ManifestFile>,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct ManifestFile {
    name: String,
    class: String,
}

fn generate_fixtures(output: &Path, valid_count: usize) -> CliResult<()> {
    if valid_count != 30 {
        return Err(CliError("E_INVALID_ARGS"));
    }
    let output = safe_output_dir(output)?;
    if fs::symlink_metadata(&output).is_ok() {
        return Err(CliError("E_OUTPUT_NOT_EMPTY"));
    }
    let parent = output.parent().ok_or(CliError("E_OUTPUT_PATH"))?;
    fs::create_dir_all(parent).map_err(|_| CliError("E_FIXTURE_WRITE"))?;
    reject_symlink_components(parent)?;
    fs::create_dir(&output).map_err(|_| CliError("E_FIXTURE_WRITE"))?;
    fs::create_dir(output.join("importable")).map_err(|_| CliError("E_FIXTURE_WRITE"))?;
    for class in ["duplicate", "corrupt", "candidate-oversize"] {
        fs::create_dir(output.join(class)).map_err(|_| CliError("E_FIXTURE_WRITE"))?;
    }
    let mut first_png = None;
    for spec in FIXTURE_CONTRACT {
        let bytes = match spec.kind {
            FixtureKind::OpaquePng => encode_static(spec.index, false, ImageFormat::Png)?,
            FixtureKind::TransparentPng => encode_static(spec.index, true, ImageFormat::Png)?,
            FixtureKind::AnimatedGif => encode_gif(spec.index)?,
            FixtureKind::AnimatedWebp => encode_animated_webp(spec.index)?,
            FixtureKind::StaticWebp { transparent } => {
                encode_static(spec.index, transparent, ImageFormat::WebP)?
            }
            FixtureKind::Duplicate => first_png.clone().ok_or(CliError("E_FIXTURE_WRITE"))?,
            FixtureKind::Corrupt => b"not an image".to_vec(),
            FixtureKind::CandidateDimension => {
                let mut bytes = Vec::new();
                DynamicImage::ImageRgba8(draw_image(
                    spec.index,
                    false,
                    CANDIDATE_MAX_DIMENSION + 1,
                ))
                .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
                .map_err(|_| CliError("E_FIXTURE_WRITE"))?;
                bytes
            }
            FixtureKind::CandidateBytes => {
                let mut bytes = encode_gif(spec.index)?;
                bytes.resize(CANDIDATE_MAX_BYTES + 1, 0);
                bytes
            }
        };
        if spec.index == 0 && spec.kind == FixtureKind::OpaquePng {
            first_png = Some(bytes.clone());
        }
        atomic_write(&output.join(spec.directory).join(spec.name), &bytes)?;
    }
    let files = expected_manifest_files();
    let manifest = Manifest {
        fixture_thresholds_are_candidate_only: true,
        candidate_max_dimension: CANDIDATE_MAX_DIMENSION,
        candidate_max_bytes: CANDIDATE_MAX_BYTES,
        unique_valid: 30,
        strict_duplicate_groups: 1,
        corrupt: 1,
        candidate_oversize: 2,
        files,
    };
    atomic_json(&output.join("manifest.json"), &manifest)?;
    println!("generated=34");
    Ok(())
}

fn expected_manifest_files() -> Vec<ManifestFile> {
    FIXTURE_CONTRACT
        .iter()
        .map(|spec| ManifestFile {
            name: spec.name.into(),
            class: spec.class.into(),
        })
        .collect()
}

fn draw_image(index: usize, transparent: bool, dimension: u32) -> RgbaImage {
    draw_image_variant(index, transparent, dimension, 0)
}

fn draw_image_variant(
    index: usize,
    transparent: bool,
    dimension: u32,
    variant: usize,
) -> RgbaImage {
    let alpha = if transparent { 150 } else { 255 };
    let base = Rgba([
        ((index * 53 + variant * 17) % 251) as u8,
        ((index * 97 + 31 + variant * 29) % 251) as u8,
        ((index * 149 + 17 + variant * 43) % 251) as u8,
        alpha,
    ]);
    let mut image = RgbaImage::from_pixel(dimension, dimension, base);
    for (position, digit) in [index / 10 % 10, index % 10].into_iter().enumerate() {
        draw_digit(&mut image, 7 + position as u32 * 11, 11, digit);
    }
    image
}

fn draw_digit(image: &mut RgbaImage, x0: u32, y0: u32, digit: usize) {
    // Built-in 3x5 decimal glyphs keep fixtures human-identifiable without assets.
    for (row, bits) in DIGIT_FONT[digit].into_iter().enumerate() {
        for column in 0..3 {
            if bits & (1 << (2 - column)) == 0 {
                continue;
            }
            for dy in 0..2 {
                for dx in 0..2 {
                    let x = x0 + column * 2 + dx;
                    let y = y0 + row as u32 * 2 + dy;
                    if x < image.width() && y < image.height() {
                        image.put_pixel(x, y, Rgba([255, 255, 255, 255]));
                    }
                }
            }
        }
    }
}

fn encode_static(index: usize, transparent: bool, format: ImageFormat) -> CliResult<Vec<u8>> {
    let mut bytes = Vec::new();
    DynamicImage::ImageRgba8(draw_image(index, transparent, 32))
        .write_to(&mut Cursor::new(&mut bytes), format)
        .map_err(|_| CliError("E_FIXTURE_WRITE"))?;
    Ok(bytes)
}

fn encode_gif(index: usize) -> CliResult<Vec<u8>> {
    let mut bytes = Vec::new();
    {
        let mut encoder = GifEncoder::new(&mut bytes);
        for offset in 0..2 {
            let mut image = draw_image_variant(index, false, 32, offset);
            for y in 0..4 {
                for x in 28..32 {
                    image.get_pixel_mut(x, y)[3] = 0;
                }
            }
            encoder
                .encode_frame(Frame::from_parts(
                    image,
                    0,
                    0,
                    Delay::from_numer_denom_ms(100, 1),
                ))
                .map_err(|_| CliError("E_FIXTURE_WRITE"))?;
        }
    }
    Ok(bytes)
}

fn encode_animated_webp(index: usize) -> CliResult<Vec<u8>> {
    let mut encoder = Encoder::new((32, 32)).map_err(|_| CliError("E_FIXTURE_WRITE"))?;
    for (offset, timestamp) in [(0, 0), (1, 100)] {
        encoder
            .add_frame(
                draw_image_variant(index, true, 32, offset).as_raw(),
                timestamp,
            )
            .map_err(|_| CliError("E_FIXTURE_WRITE"))?;
    }
    Ok(encoder
        .finalize(200)
        .map_err(|_| CliError("E_FIXTURE_WRITE"))?
        .to_vec())
}

fn preflight_fixtures(input: &Path) -> CliResult<()> {
    let input = safe_input_dir(input)?;
    let manifest: Manifest = serde_json::from_slice(
        &fs::read(input.join("manifest.json")).map_err(|_| CliError("E_PREFLIGHT"))?,
    )
    .map_err(|_| CliError("E_PREFLIGHT"))?;
    if !manifest.fixture_thresholds_are_candidate_only
        || manifest.candidate_max_dimension != CANDIDATE_MAX_DIMENSION
        || manifest.candidate_max_bytes != CANDIDATE_MAX_BYTES
        || manifest.unique_valid != 30
        || manifest.strict_duplicate_groups != 1
        || manifest.corrupt != 1
        || manifest.candidate_oversize != 2
        || manifest.files.len() != 34
        || manifest.files != expected_manifest_files()
    {
        return Err(CliError("E_PREFLIGHT"));
    }
    validate_fixture_layout(&input)?;
    let mut hashes: HashMap<String, usize> = HashMap::new();
    let mut opaque_png = 0;
    let mut transparent_png = 0;
    let mut animated_gif = 0;
    let mut animated_webp = 0;
    let mut static_webp = 0;
    let mut corrupt = 0;
    let mut dimension_oversize = 0;
    let mut bytes_oversize = 0;
    let mut first_png_bytes = None;
    for spec in FIXTURE_CONTRACT {
        let class_root = safe_child(&input, spec.directory)?;
        let path = safe_child(&class_root, spec.name)?;
        let bytes = fs::read(path).map_err(|_| CliError("E_PREFLIGHT"))?;
        let fingerprint = match fingerprint_bytes(&bytes) {
            Ok(value) => value,
            Err(_) if spec.kind == FixtureKind::Corrupt => {
                corrupt += 1;
                continue;
            }
            Err(_) => return Err(CliError("E_PREFLIGHT")),
        };
        validate_fixture_visual(spec, &bytes, &fingerprint)?;
        match spec.kind {
            FixtureKind::OpaquePng
            | FixtureKind::TransparentPng
            | FixtureKind::AnimatedGif
            | FixtureKind::AnimatedWebp
            | FixtureKind::StaticWebp { .. } => {
                if fingerprint.width > manifest.candidate_max_dimension
                    || fingerprint.height > manifest.candidate_max_dimension
                    || bytes.len() > manifest.candidate_max_bytes
                {
                    return Err(CliError("E_PREFLIGHT"));
                }
                match spec.kind {
                    FixtureKind::OpaquePng => {
                        opaque_png += 1;
                        if spec.index == 0 {
                            first_png_bytes = Some(bytes.clone());
                        }
                    }
                    FixtureKind::TransparentPng => transparent_png += 1,
                    FixtureKind::AnimatedGif => animated_gif += 1,
                    FixtureKind::AnimatedWebp => animated_webp += 1,
                    FixtureKind::StaticWebp { .. } => static_webp += 1,
                    _ => unreachable!(),
                }
                if hashes.insert(fingerprint.sha256, 1).is_some() {
                    return Err(CliError("E_PREFLIGHT"));
                }
            }
            FixtureKind::Duplicate => {
                if first_png_bytes.as_deref() != Some(bytes.as_slice()) {
                    return Err(CliError("E_PREFLIGHT"));
                }
            }
            FixtureKind::CandidateDimension | FixtureKind::CandidateBytes => {
                let dimension = fingerprint.width > manifest.candidate_max_dimension
                    || fingerprint.height > manifest.candidate_max_dimension;
                let byte_size = bytes.len() > manifest.candidate_max_bytes;
                match spec.kind {
                    FixtureKind::CandidateDimension if dimension && !byte_size => {
                        dimension_oversize += 1
                    }
                    FixtureKind::CandidateBytes if byte_size && !dimension => bytes_oversize += 1,
                    _ => return Err(CliError("E_PREFLIGHT")),
                }
            }
            _ => return Err(CliError("E_PREFLIGHT")),
        }
    }
    let unique_valid = hashes.len();
    let exact_mix = (
        opaque_png,
        transparent_png,
        animated_gif,
        animated_webp,
        static_webp,
    ) == (10, 6, 6, 4, 4);
    if unique_valid != manifest.unique_valid
        || !exact_mix
        || corrupt != manifest.corrupt
        || dimension_oversize != 1
        || bytes_oversize != 1
    {
        return Err(CliError("E_PREFLIGHT"));
    }
    println!(
        "unique_valid={unique_valid} duplicate_groups=1 corrupt={corrupt} candidate_oversize=2"
    );
    Ok(())
}

fn validate_fixture_visual(
    spec: FixtureSpec,
    bytes: &[u8],
    fingerprint: &MediaFingerprint,
) -> CliResult<()> {
    let (format, frame_count, dimension, transparent) = match spec.kind {
        FixtureKind::OpaquePng => ("png", 1, 32, false),
        FixtureKind::TransparentPng => ("png", 1, 32, true),
        FixtureKind::AnimatedGif => ("gif", 2, 32, true),
        FixtureKind::AnimatedWebp => ("webp", 2, 32, true),
        FixtureKind::StaticWebp { transparent } => ("webp", 1, 32, transparent),
        FixtureKind::Duplicate => ("png", 1, 32, false),
        FixtureKind::CandidateDimension => ("png", 1, CANDIDATE_MAX_DIMENSION + 1, false),
        FixtureKind::CandidateBytes => ("gif", 2, 32, true),
        FixtureKind::Corrupt => return Err(CliError("E_PREFLIGHT")),
    };
    if fingerprint.format != format
        || fingerprint.frame_count != frame_count
        || fingerprint.width != dimension
        || fingerprint.height != dimension
    {
        return Err(CliError("E_PREFLIGHT"));
    }
    let frames = decode_fixture_frames(spec.kind, bytes)?;
    if frames.len() != frame_count {
        return Err(CliError("E_PREFLIGHT"));
    }
    for (variant, frame) in frames.iter().enumerate() {
        if frame.width() != dimension || frame.height() != dimension {
            return Err(CliError("E_PREFLIGHT"));
        }
        let has_transparency = frame.pixels().any(|pixel| pixel[3] < 255);
        if has_transparency != transparent {
            return Err(CliError("E_PREFLIGHT"));
        }
        validate_number_and_color(frame, spec.index, variant, spec.kind)?;
    }
    if frame_count == 2 && frames[0].as_raw() == frames[1].as_raw() {
        return Err(CliError("E_PREFLIGHT"));
    }
    Ok(())
}

fn decode_fixture_frames(kind: FixtureKind, bytes: &[u8]) -> CliResult<Vec<RgbaImage>> {
    let frames = match kind {
        FixtureKind::AnimatedGif | FixtureKind::CandidateBytes => {
            GifDecoder::new(BufReader::new(Cursor::new(bytes)))
                .map_err(|_| CliError("E_PREFLIGHT"))?
                .into_frames()
                .collect_frames()
                .map_err(|_| CliError("E_PREFLIGHT"))?
        }
        FixtureKind::AnimatedWebp => WebPDecoder::new(BufReader::new(Cursor::new(bytes)))
            .map_err(|_| CliError("E_PREFLIGHT"))?
            .into_frames()
            .collect_frames()
            .map_err(|_| CliError("E_PREFLIGHT"))?,
        _ => {
            return image::load_from_memory(bytes)
                .map(|image| vec![image.to_rgba8()])
                .map_err(|_| CliError("E_PREFLIGHT"));
        }
    };
    Ok(frames.into_iter().map(Frame::into_buffer).collect())
}

fn validate_number_and_color(
    frame: &RgbaImage,
    index: usize,
    variant: usize,
    kind: FixtureKind,
) -> CliResult<()> {
    let alpha = match kind {
        FixtureKind::TransparentPng
        | FixtureKind::AnimatedWebp
        | FixtureKind::StaticWebp { transparent: true } => 150,
        FixtureKind::AnimatedGif | FixtureKind::CandidateBytes => 255,
        _ => 255,
    };
    let expected = Rgba([
        ((index * 53 + variant * 17) % 251) as u8,
        ((index * 97 + 31 + variant * 29) % 251) as u8,
        ((index * 149 + 17 + variant * 43) % 251) as u8,
        alpha,
    ]);
    let actual = frame.get_pixel(0, 0);
    if actual
        .0
        .into_iter()
        .zip(expected.0)
        .any(|(left, right)| left.abs_diff(right) > 28)
    {
        return Err(CliError("E_PREFLIGHT"));
    }
    for y in 11..21 {
        for x in 7..24 {
            let pixel = frame.get_pixel(x, y);
            let white = pixel[0] >= 220 && pixel[1] >= 220 && pixel[2] >= 220 && pixel[3] >= 220;
            if white != glyph_pixel(index, x, y) {
                return Err(CliError("E_PREFLIGHT"));
            }
        }
    }
    Ok(())
}

fn glyph_pixel(index: usize, x: u32, y: u32) -> bool {
    for (position, digit) in [index / 10 % 10, index % 10].into_iter().enumerate() {
        let x0 = 7 + position as u32 * 11;
        if !(x0..x0 + 6).contains(&x) || !(11..21).contains(&y) {
            continue;
        }
        let column = (x - x0) / 2;
        let row = ((y - 11) / 2) as usize;
        return DIGIT_FONT[digit][row] & (1 << (2 - column)) != 0;
    }
    false
}

fn validate_fixture_layout(input: &Path) -> CliResult<()> {
    let expected_root: HashSet<&str> = [
        "manifest.json",
        "importable",
        "duplicate",
        "corrupt",
        "candidate-oversize",
    ]
    .into_iter()
    .collect();
    let root_entries = directory_entries(input)?;
    if root_entries.len() != expected_root.len()
        || root_entries
            .keys()
            .any(|name| !expected_root.contains(name.as_str()))
        || root_entries.get("manifest.json") != Some(&false)
        || ["importable", "duplicate", "corrupt", "candidate-oversize"]
            .into_iter()
            .any(|directory| root_entries.get(directory) != Some(&true))
    {
        return Err(CliError("E_PREFLIGHT"));
    }

    for (directory, expected_count) in [
        ("importable", 30),
        ("duplicate", 1),
        ("corrupt", 1),
        ("candidate-oversize", 2),
    ] {
        let expected: HashSet<&str> = FIXTURE_CONTRACT
            .iter()
            .filter(|spec| spec.directory == directory)
            .map(|spec| spec.name)
            .collect();
        let actual = directory_entries(&input.join(directory))?;
        if expected.len() != expected_count
            || actual.len() != expected_count
            || actual.values().any(|is_directory| *is_directory)
            || actual.keys().any(|name| !expected.contains(name.as_str()))
        {
            return Err(CliError("E_PREFLIGHT"));
        }
    }
    Ok(())
}

fn directory_entries(path: &Path) -> CliResult<HashMap<String, bool>> {
    let mut entries = HashMap::new();
    for entry in fs::read_dir(path).map_err(|_| CliError("E_PREFLIGHT"))? {
        let entry = entry.map_err(|_| CliError("E_PREFLIGHT"))?;
        let file_type = entry.file_type().map_err(|_| CliError("E_PREFLIGHT"))?;
        if file_type.is_symlink() || (!file_type.is_dir() && !file_type.is_file()) {
            return Err(CliError("E_PREFLIGHT"));
        }
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| CliError("E_PREFLIGHT"))?;
        if entries.insert(name, file_type.is_dir()).is_some() {
            return Err(CliError("E_PREFLIGHT"));
        }
    }
    Ok(entries)
}

#[derive(Serialize, Deserialize)]
struct PublicSnapshot {
    assets: Vec<PublicAsset>,
}

#[derive(Serialize, Deserialize)]
struct PublicAsset {
    relative_path: PathBuf,
    fingerprint: MediaFingerprint,
}

fn public_snapshot(assets: Vec<ScannedAsset>) -> PublicSnapshot {
    PublicSnapshot {
        assets: assets
            .into_iter()
            .map(|asset| PublicAsset {
                relative_path: asset.relative_path,
                fingerprint: asset.fingerprint,
            })
            .collect(),
    }
}

fn write_scan(root: &Path, output: &Path, qq: bool) -> CliResult<()> {
    let output = safe_output_file(output, false)?;
    let scan_root = if qq {
        discover_qq_personal_emoji(root).map_err(|_| CliError("E_QQ_SCAN"))?
    } else {
        safe_input_dir(root)?
    };
    let assets = scan_media_tree(&scan_root)
        .map_err(|_| CliError(if qq { "E_QQ_SCAN" } else { "E_WECHAT_SCAN" }))?;
    atomic_json_create_new(&output, &public_snapshot(assets))?;
    println!("scan_complete");
    Ok(())
}

fn profile_check(profile_path: &Path, stage: ProfileStage) -> CliResult<(WeChatProfile, AxClient)> {
    let profile_path = input_path(profile_path)?;
    let profile =
        WeChatProfile::load(profile_path).map_err(|_| CliError("E_PROFILE_UNSUPPORTED"))?;
    let helper = env::var_os("STICKER_POC_AX_HELPER").ok_or(CliError("E_AX_PERMISSION"))?;
    let mut client = AxClient::spawn(helper).map_err(|_| CliError("E_AX_PERMISSION"))?;
    let permission = client
        .request(AxCommand::Permission { prompt: false })
        .map_err(|_| CliError("E_AX_PERMISSION"))?;
    if permission.trusted != Some(true) {
        return Err(CliError("E_AX_PERMISSION"));
    }
    client
        .require_compatible(&profile)
        .map_err(map_import_error)?;
    client
        .require_frontmost(&profile.bundle_id)
        .map_err(map_import_error)?;
    let selectors = match stage {
        ProfileStage::Ready => vec![&profile.ready_marker, &profile.add_button],
        ProfileStage::File => vec![&profile.file_field, &profile.open_button],
        ProfileStage::Confirm => vec![&profile.confirm_button],
        ProfileStage::Completion => vec![&profile.completion_marker],
    };
    for selector in selectors {
        client
            .require_unique(&profile.bundle_id, selector)
            .map_err(map_import_error)?;
    }
    println!("profile_identity_stage_selectors_compatible");
    Ok((profile, client))
}

fn map_import_error(error: ImportError) -> CliError {
    match error {
        ImportError::PermissionDenied => CliError("E_AX_PERMISSION"),
        ImportError::TargetClosed => CliError("E_TARGET_CLOSED"),
        ImportError::UiMismatch => CliError("E_TARGET_UI_MISMATCH"),
        ImportError::TimedOut => CliError("E_TARGET_TIMEOUT"),
        ImportError::InvalidMediaPath | ImportError::Protocol => CliError("E_AX_PROTOCOL"),
    }
}

struct LiveAutomation<'a> {
    client: AxClient,
    profile: WeChatProfile,
    wechat_root: &'a Path,
}

impl BatchAutomation for LiveAutomation<'_> {
    fn snapshot_target(&mut self) -> Result<Vec<ScannedAsset>, ImportError> {
        scan_media_tree(self.wechat_root).map_err(|_| ImportError::Protocol)
    }
    fn import(&mut self, staged_path: &Path) -> Result<(), ImportError> {
        import_one(&mut self.client, &self.profile, staged_path)
    }
}

fn run_batch(
    qq_root: &Path,
    source_snapshot: &Path,
    wechat_root: &Path,
    profile_path: &Path,
    db: &Path,
    stop_after: Option<usize>,
) -> CliResult<()> {
    if stop_after == Some(0) {
        return Err(CliError("E_INVALID_ARGS"));
    }
    let db = safe_output_file(db, false)?;
    let _lock = JobLock::acquire(&db)?;
    match fs::symlink_metadata(&db) {
        Ok(_) => return Err(CliError("E_JOB_DB_EXISTS")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return Err(CliError("E_JOB_DB")),
    }
    let source_snapshot = input_path(source_snapshot)?;
    let source: PublicSnapshot = serde_json::from_slice(
        &fs::read(source_snapshot).map_err(|_| CliError("E_SOURCE_SNAPSHOT"))?,
    )
    .map_err(|_| CliError("E_SOURCE_SNAPSHOT"))?;
    let qq_media = discover_qq_personal_emoji(qq_root)
        .map_err(|_| CliError("E_QQ_SCAN"))?
        .canonicalize()
        .map_err(|_| CliError("E_QQ_SCAN"))?;
    let wechat_root = safe_input_dir(wechat_root)?;
    let job_assets = create_job_assets(&db)?;
    let staged_assets = stage_source_assets(source.assets, &qq_media, &job_assets.staged)?;
    validate_staged_set(&job_assets.staged, &staged_assets)?;
    let (profile, client) = profile_check(profile_path, ProfileStage::Ready)?;
    let items: Vec<NewItem> = staged_assets
        .into_iter()
        .map(|(fingerprint, staged)| {
            Ok(NewItem {
                source_sha256: fingerprint.sha256,
                staged_path: staged.to_str().ok_or(CliError("E_STAGING"))?.to_owned(),
            })
        })
        .collect::<CliResult<_>>()?;
    let store = JobStore::initialize(&db, &items).map_err(|_| CliError("E_JOB_DB"))?;
    let mut automation = LiveAutomation {
        client,
        profile,
        wechat_root: &wechat_root,
    };
    let exit = JobRunner::new(&store, job_assets.snapshots, &mut automation)
        .run(stop_after)
        .map_err(map_runner)?;
    match exit {
        sticker_job::BatchExit::Complete => println!("batch_complete"),
        sticker_job::BatchExit::StoppedAfter(count) => println!("batch_stopped_after={count}"),
        sticker_job::BatchExit::Incomplete { .. } => return Err(CliError("E_BATCH_INCOMPLETE")),
        sticker_job::BatchExit::FinishedWithFailures { .. } => {
            return Err(CliError("E_BATCH_FAILURES"));
        }
    }
    Ok(())
}

fn job_assets_root(db: &Path) -> PathBuf {
    db.with_extension(format!(
        "{}.assets",
        db.extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("job")
    ))
}

fn job_lock_path(db: &Path) -> PathBuf {
    db.with_extension(format!(
        "{}.lock",
        db.extension()
            .and_then(|value| value.to_str())
            .unwrap_or("job")
    ))
}

fn create_job_assets(db: &Path) -> CliResult<JobAssets> {
    let root = job_assets_root(db);
    reject_symlink_components(&root)?;
    let root_exists = match fs::symlink_metadata(&root) {
        Ok(metadata) if private_directory(&metadata) => true,
        Ok(_) => return Err(CliError("E_JOB_ASSETS")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(_) => return Err(CliError("E_JOB_ASSETS")),
    };
    if !root_exists {
        create_private_dir(&root).map_err(|_| CliError("E_JOB_ASSETS"))?;
    }
    let staged = root.join("staged");
    let snapshots = root.join("snapshots");
    for child in [&staged, &snapshots] {
        reject_symlink_components(child).map_err(|_| CliError("E_JOB_ASSETS"))?;
        match fs::symlink_metadata(child) {
            Ok(metadata) if private_directory(&metadata) => {}
            Ok(_) => return Err(CliError("E_JOB_ASSETS")),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                create_private_dir(child).map_err(|_| CliError("E_JOB_ASSETS"))?;
            }
            Err(_) => return Err(CliError("E_JOB_ASSETS")),
        }
    }
    open_job_assets(db)
}

fn validate_staged_set(
    staged_dir: &Path,
    staged_assets: &[(MediaFingerprint, PathBuf)],
) -> CliResult<()> {
    let expected = staged_assets
        .iter()
        .map(|(_, path)| {
            path.file_name()
                .map(ToOwned::to_owned)
                .ok_or(CliError("E_STAGING"))
        })
        .collect::<CliResult<std::collections::BTreeSet<_>>>()?;
    let mut actual = std::collections::BTreeSet::new();
    for entry in fs::read_dir(staged_dir).map_err(|_| CliError("E_STAGING"))? {
        let entry = entry.map_err(|_| CliError("E_STAGING"))?;
        let file_type = entry.file_type().map_err(|_| CliError("E_STAGING"))?;
        if !file_type.is_file() || file_type.is_symlink() || !actual.insert(entry.file_name()) {
            return Err(CliError("E_STAGING"));
        }
    }
    if actual != expected {
        return Err(CliError("E_STAGING"));
    }
    Ok(())
}

fn open_job_assets(db: &Path) -> CliResult<JobAssets> {
    let root = job_assets_root(db);
    let staged = root.join("staged");
    let snapshots = root.join("snapshots");
    for directory in [&root, &staged, &snapshots] {
        reject_symlink_components(directory).map_err(|_| CliError("E_JOB_ASSETS"))?;
        let metadata = fs::symlink_metadata(directory).map_err(|_| CliError("E_JOB_ASSETS"))?;
        if !private_directory(&metadata) {
            return Err(CliError("E_JOB_ASSETS"));
        }
    }
    Ok(JobAssets { staged, snapshots })
}

fn create_private_dir(path: &Path) -> std::io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn private_directory(metadata: &fs::Metadata) -> bool {
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o777 != 0o700 {
            return false;
        }
    }
    true
}

fn stage_source_assets(
    assets: Vec<PublicAsset>,
    qq_media: &Path,
    staged_dir: &Path,
) -> CliResult<Vec<(MediaFingerprint, PathBuf)>> {
    ensure_staged_dir(staged_dir)?;
    let mut staged_assets = Vec::with_capacity(assets.len());
    let mut seen_content = HashMap::<String, MediaFingerprint>::new();
    for asset in assets {
        let source = safe_relative_join(qq_media, &asset.relative_path)?;
        let bytes = fs::read(source).map_err(|_| CliError("E_SOURCE_CHANGED"))?;
        let fingerprint = fingerprint_bytes(&bytes).map_err(|_| CliError("E_SOURCE_CHANGED"))?;
        if fingerprint != asset.fingerprint {
            return Err(CliError("E_SOURCE_CHANGED"));
        }
        if let Some(previous) = seen_content.get(&fingerprint.sha256) {
            if previous != &fingerprint {
                return Err(CliError("E_SOURCE_CHANGED"));
            }
            continue;
        }
        seen_content.insert(fingerprint.sha256.clone(), fingerprint.clone());
        let extension = media_extension(&fingerprint)?;
        let staged_path = staged_dir.join(format!("{}.{}", fingerprint.sha256, extension));
        match fs::symlink_metadata(&staged_path) {
            Ok(_) => validate_existing_stage(&staged_path, &bytes, &fingerprint)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                atomic_stage_write(&staged_path, &bytes)?;
                validate_existing_stage(&staged_path, &bytes, &fingerprint)?;
            }
            Err(_) => return Err(CliError("E_STAGING")),
        }
        staged_assets.push((fingerprint, staged_path));
    }
    Ok(staged_assets)
}

fn atomic_stage_write(path: &Path, bytes: &[u8]) -> CliResult<()> {
    atomic_stage_write_with_after_publish(path, bytes, || {})
}

fn atomic_stage_write_with_after_publish(
    path: &Path,
    bytes: &[u8],
    after_publish: impl FnOnce(),
) -> CliResult<()> {
    let parent = path.parent().ok_or(CliError("E_STAGING"))?;
    reject_symlink_components(parent)?;
    let temporary = parent.join(format!(".staging-{}.tmp", Uuid::new_v4()));
    let result = (|| -> std::io::Result<()> {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(0o400))?;
        }
        file.sync_all()?;
        publish_no_replace(&temporary, path)?;
        after_publish();
        fs::File::open(parent)?.sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result.map_err(|_| CliError("E_STAGING"))
}

fn ensure_staged_dir(path: &Path) -> CliResult<()> {
    reject_symlink_components(path)?;
    match fs::symlink_metadata(path) {
        Ok(metadata) if private_directory(&metadata) => Ok(()),
        Ok(_) => Err(CliError("E_STAGING")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            create_private_dir(path).map_err(|_| CliError("E_STAGING"))
        }
        Err(_) => Err(CliError("E_STAGING")),
    }
}

fn media_extension(fingerprint: &MediaFingerprint) -> CliResult<&'static str> {
    match fingerprint.format.as_str() {
        "png" => Ok("png"),
        "gif" => Ok("gif"),
        "webp" => Ok("webp"),
        _ => Err(CliError("E_SOURCE_UNSUPPORTED")),
    }
}

fn validate_existing_stage(
    path: &Path,
    expected_bytes: &[u8],
    expected: &MediaFingerprint,
) -> CliResult<()> {
    let (actual, actual_fingerprint) = read_stage_no_follow(path)?;
    if actual != expected_bytes || actual_fingerprint != *expected {
        return Err(CliError("E_STAGING"));
    }
    Ok(())
}

fn read_stage_no_follow(path: &Path) -> CliResult<(Vec<u8>, MediaFingerprint)> {
    let metadata = fs::symlink_metadata(path).map_err(|_| CliError("E_STAGING"))?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err(CliError("E_STAGING"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        if metadata.nlink() != 1 || metadata.permissions().mode() & 0o777 != 0o400 {
            return Err(CliError("E_STAGING"));
        }
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    let mut file = options.open(path).map_err(|_| CliError("E_STAGING"))?;
    let opened_metadata = file.metadata().map_err(|_| CliError("E_STAGING"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        if opened_metadata.nlink() != 1
            || opened_metadata.permissions().mode() & 0o777 != 0o400
            || opened_metadata.dev() != metadata.dev()
            || opened_metadata.ino() != metadata.ino()
        {
            return Err(CliError("E_STAGING"));
        }
    }
    if !opened_metadata.is_file() {
        return Err(CliError("E_STAGING"));
    }
    let mut actual = Vec::new();
    file.read_to_end(&mut actual)
        .map_err(|_| CliError("E_STAGING"))?;
    let fingerprint = fingerprint_bytes(&actual).map_err(|_| CliError("E_STAGING"))?;
    Ok((actual, fingerprint))
}

fn resume_batch(
    _qq_root: &Path,
    wechat_root: &Path,
    profile_path: &Path,
    db: &Path,
) -> CliResult<()> {
    let db = safe_output_file(db, false)?;
    let _lock = JobLock::acquire(&db)?;
    if !db.is_file() {
        return Err(CliError("E_JOB_DB_NOT_FOUND"));
    }
    let wechat_root = safe_input_dir(wechat_root)?;
    let job_assets = open_job_assets(&db)?;
    let store = JobStore::open_existing(&db).map_err(|_| CliError("E_JOB_DB"))?;
    validate_job_sources(&store, &job_assets.staged)?;
    let (profile, client) = profile_check(profile_path, ProfileStage::Ready)?;
    let mut automation = LiveAutomation {
        client,
        profile,
        wechat_root: &wechat_root,
    };
    let exit = JobRunner::new(&store, job_assets.snapshots, &mut automation)
        .resume()
        .map_err(map_runner)?;
    match exit {
        sticker_job::BatchExit::Complete => {
            println!("batch_complete");
            Ok(())
        }
        sticker_job::BatchExit::StoppedAfter(_) | sticker_job::BatchExit::Incomplete { .. } => {
            Err(CliError("E_BATCH_INCOMPLETE"))
        }
        sticker_job::BatchExit::FinishedWithFailures { .. } => Err(CliError("E_BATCH_FAILURES")),
    }
}

impl JobLock {
    fn acquire(db: &Path) -> CliResult<Self> {
        let lock_path = job_lock_path(db);
        reject_symlink_components(&lock_path)?;
        let parent = lock_path.parent().ok_or(CliError("E_JOB_LOCK"))?;
        fs::create_dir_all(parent).map_err(|_| CliError("E_JOB_LOCK"))?;
        let mut options = fs::OpenOptions::new();
        options.read(true).write(true).create(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
        }
        let file = options
            .open(&lock_path)
            .map_err(|_| CliError("E_JOB_LOCK"))?;
        let metadata = file.metadata().map_err(|_| CliError("E_JOB_LOCK"))?;
        if !metadata.is_file() {
            return Err(CliError("E_JOB_LOCK"));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if metadata.nlink() != 1 {
                return Err(CliError("E_JOB_LOCK"));
            }
        }
        file.try_lock_exclusive().map_err(|error| {
            if error.kind() == std::io::ErrorKind::WouldBlock {
                CliError("E_JOB_LOCKED")
            } else {
                CliError("E_JOB_LOCK")
            }
        })?;
        Ok(Self { _file: file })
    }
}

fn validate_job_sources(store: &JobStore, staged_dir: &Path) -> CliResult<()> {
    let items = store.all_items().map_err(|_| CliError("E_JOB_DB"))?;
    if items.is_empty() {
        return Ok(());
    }
    reject_symlink_components(staged_dir)?;
    let staged_dir = staged_dir
        .canonicalize()
        .map_err(|_| CliError("E_SOURCE_CHANGED"))?;
    for item in items {
        let stored = Path::new(&item.staged_path);
        reject_symlink_components(stored).map_err(|_| CliError("E_SOURCE_CHANGED"))?;
        let canonical = stored
            .canonicalize()
            .map_err(|_| CliError("E_SOURCE_CHANGED"))?;
        if canonical != stored || canonical.parent() != Some(staged_dir.as_path()) {
            return Err(CliError("E_SOURCE_CHANGED"));
        }
        let (_, fingerprint) =
            read_stage_no_follow(&canonical).map_err(|_| CliError("E_SOURCE_CHANGED"))?;
        if fingerprint.sha256 != item.source_sha256 {
            return Err(CliError("E_SOURCE_CHANGED"));
        }
        let extension = media_extension(&fingerprint)?;
        let expected_name = format!("{}.{}", fingerprint.sha256, extension);
        if canonical.file_name().and_then(|name| name.to_str()) != Some(expected_name.as_str()) {
            return Err(CliError("E_SOURCE_CHANGED"));
        }
    }
    Ok(())
}

fn map_runner(error: sticker_job::RunnerError) -> CliError {
    match error {
        sticker_job::RunnerError::BatchPaused => CliError("E_BATCH_PAUSED"),
        sticker_job::RunnerError::Automation(error) => map_import_error(error),
        _ => CliError("E_BATCH"),
    }
}

fn report(db: &Path, output: &Path, sanitized: bool, force: bool) -> CliResult<()> {
    let output = safe_output_file(output, sanitized)?;
    let db = safe_existing_db(db)?;
    reject_reserved_job_output(&output, &db)?;
    if output == db {
        return Err(CliError("E_REPORT_OUTPUT"));
    }
    let replaceable = match fs::symlink_metadata(&output) {
        Ok(_) => {
            if same_file::is_same_file(&output, &db).map_err(|_| CliError("E_REPORT_OUTPUT"))? {
                return Err(CliError("E_REPORT_OUTPUT"));
            }
            if !force {
                return Err(CliError("E_REPORT_OUTPUT_EXISTS"));
            }
            Some(validate_existing_report(&output)?)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => return Err(CliError("E_REPORT_OUTPUT")),
    };
    let store = JobStore::open_read_only(&db).map_err(|_| CliError("E_JOB_DB"))?;
    let mut counts = BTreeMap::new();
    for item in store.all_items().map_err(|_| CliError("E_JOB_DB"))? {
        *counts.entry(item.state.as_str()).or_insert(0usize) += 1;
    }
    let mut text = String::from(REPORT_MARKER);
    text.push_str("# Sticker PoC report\n\nSanitized: yes\n\n");
    for (state, count) in counts {
        text.push_str(&format!("- {state}: {count}\n"));
    }
    match replaceable {
        Some(existing) => atomic_force_report(&output, &db, text.as_bytes(), &existing)?,
        None => atomic_create_new(&output, text.as_bytes())?,
    }
    println!("report_complete");
    Ok(())
}

struct ValidatedExistingReport {
    file: fs::File,
    identity: same_file::Handle,
}

fn validate_existing_report(path: &Path) -> CliResult<ValidatedExistingReport> {
    let (mut file, identity) = validate_existing_regular(path)?;
    let mut marker = vec![0; REPORT_MARKER.len()];
    file.read_exact(&mut marker)
        .map_err(|_| CliError("E_REPORT_OUTPUT"))?;
    if marker != REPORT_MARKER.as_bytes() {
        return Err(CliError("E_REPORT_OUTPUT"));
    }
    Ok(ValidatedExistingReport { file, identity })
}

fn validate_existing_regular(path: &Path) -> CliResult<(fs::File, same_file::Handle)> {
    reject_symlink_components(path)?;
    let metadata = fs::symlink_metadata(path).map_err(|_| CliError("E_REPORT_OUTPUT"))?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err(CliError("E_REPORT_OUTPUT"));
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    let file = options
        .open(path)
        .map_err(|_| CliError("E_REPORT_OUTPUT"))?;
    let opened = file.metadata().map_err(|_| CliError("E_REPORT_OUTPUT"))?;
    if !opened.is_file() {
        return Err(CliError("E_REPORT_OUTPUT"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.nlink() != 1
            || opened.nlink() != 1
            || metadata.dev() != opened.dev()
            || metadata.ino() != opened.ino()
        {
            return Err(CliError("E_REPORT_OUTPUT"));
        }
    }
    let identity =
        same_file::Handle::from_file(file.try_clone().map_err(|_| CliError("E_REPORT_OUTPUT"))?)
            .map_err(|_| CliError("E_REPORT_OUTPUT"))?;
    Ok((file, identity))
}

fn reject_reserved_job_output(output: &Path, db: &Path) -> CliResult<()> {
    let lock = job_lock_path(db);
    let assets = job_assets_root(db);
    if output == lock || output.starts_with(&assets) {
        return Err(CliError("E_REPORT_OUTPUT"));
    }
    if output.exists()
        && lock.exists()
        && same_file::is_same_file(output, lock).map_err(|_| CliError("E_REPORT_OUTPUT"))?
    {
        return Err(CliError("E_REPORT_OUTPUT"));
    }
    Ok(())
}

fn repo_root() -> CliResult<PathBuf> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .map_err(|_| CliError("E_OUTPUT_PATH"))
}

fn resolve(path: &Path) -> CliResult<PathBuf> {
    if path
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(CliError("E_OUTPUT_PATH"));
    }
    Ok(if path.is_absolute() {
        path.to_path_buf()
    } else {
        repo_root()?.join(path)
    })
}

fn reject_symlink_components(path: &Path) -> CliResult<()> {
    let mut current = PathBuf::new();
    for component in path.components() {
        current.push(component.as_os_str());
        match fs::symlink_metadata(&current) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(CliError("E_OUTPUT_PATH"));
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(CliError("E_OUTPUT_PATH")),
        }
    }
    Ok(())
}

fn safe_output_dir(path: &Path) -> CliResult<PathBuf> {
    let path = resolve(path)?;
    reject_symlink_components(&path)?;
    let allowed = repo_root()?.join("target/poc");
    if !path.starts_with(allowed) {
        return Err(CliError("E_OUTPUT_PATH"));
    }
    Ok(path)
}

fn safe_output_file(path: &Path, sanitized_exception: bool) -> CliResult<PathBuf> {
    let path = resolve(path)?;
    reject_symlink_components(&path)?;
    if !sanitized_exception && !path.starts_with(repo_root()?.join("target/poc")) {
        return Err(CliError("E_OUTPUT_PATH"));
    }
    Ok(path)
}

fn safe_existing_db(path: &Path) -> CliResult<PathBuf> {
    let path = safe_output_file(path, false)?;
    if !path.is_file() {
        return Err(CliError("E_JOB_DB_NOT_FOUND"));
    }
    path.canonicalize()
        .map_err(|_| CliError("E_JOB_DB_NOT_FOUND"))
}

fn safe_input_dir(path: &Path) -> CliResult<PathBuf> {
    input_path(path).and_then(|path| {
        if path.is_dir() {
            Ok(path)
        } else {
            Err(CliError("E_INPUT_PATH"))
        }
    })
}

fn input_path(path: &Path) -> CliResult<PathBuf> {
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        repo_root()?.join(path)
    };
    path.canonicalize().map_err(|_| CliError("E_INPUT_PATH"))
}

fn safe_child(root: &Path, relative: &str) -> CliResult<PathBuf> {
    safe_relative_join(root, Path::new(relative))
}

fn safe_relative_join(root: &Path, relative: &Path) -> CliResult<PathBuf> {
    if relative.is_absolute()
        || relative
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(CliError("E_INPUT_PATH"));
    }
    let path = root
        .join(relative)
        .canonicalize()
        .map_err(|_| CliError("E_INPUT_PATH"))?;
    if !path.starts_with(root) {
        return Err(CliError("E_INPUT_PATH"));
    }
    Ok(path)
}

fn atomic_json(path: &Path, value: &impl Serialize) -> CliResult<()> {
    atomic_write(
        path,
        &serde_json::to_vec_pretty(value).map_err(|_| CliError("E_OUTPUT_WRITE"))?,
    )
}

fn atomic_json_create_new(path: &Path, value: &impl Serialize) -> CliResult<()> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|_| CliError("E_OUTPUT_WRITE"))?;
    atomic_create_new(path, &bytes).map_err(|_| CliError("E_OUTPUT_WRITE"))
}

fn atomic_write(path: &Path, bytes: &[u8]) -> CliResult<()> {
    reject_symlink_components(path)?;
    let parent = path.parent().ok_or(CliError("E_OUTPUT_PATH"))?;
    fs::create_dir_all(parent).map_err(|_| CliError("E_OUTPUT_WRITE"))?;
    reject_symlink_components(parent)?;
    let temporary = parent.join(format!(".sticker-poc-{}.tmp", Uuid::new_v4()));
    let result = (|| -> std::io::Result<()> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&temporary, path)?;
        fs::File::open(parent)?.sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result.map_err(|_| CliError("E_OUTPUT_WRITE"))
}

fn atomic_create_new(path: &Path, bytes: &[u8]) -> CliResult<()> {
    reject_symlink_components(path)?;
    let parent = path.parent().ok_or(CliError("E_OUTPUT_PATH"))?;
    fs::create_dir_all(parent).map_err(|_| CliError("E_OUTPUT_WRITE"))?;
    reject_symlink_components(parent)?;
    let temporary = parent.join(format!(".sticker-poc-{}.tmp", Uuid::new_v4()));
    let result = (|| -> std::io::Result<()> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        publish_no_replace(&temporary, path)?;
        fs::File::open(parent)?.sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result.map_err(|error| {
        if error.kind() == std::io::ErrorKind::AlreadyExists {
            CliError("E_REPORT_OUTPUT_EXISTS")
        } else {
            CliError("E_OUTPUT_WRITE")
        }
    })
}

fn publish_no_replace(source: &Path, destination: &Path) -> std::io::Result<()> {
    #[cfg(any(
        target_vendor = "apple",
        target_os = "linux",
        target_os = "android",
        target_os = "redox"
    ))]
    {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        renameat_with(CWD, source, CWD, destination, RenameFlags::NOREPLACE).map_err(Into::into)
    }
    #[cfg(not(any(
        target_vendor = "apple",
        target_os = "linux",
        target_os = "android",
        target_os = "redox"
    )))]
    {
        let _ = (source, destination);
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "atomic no-replace publication is unavailable",
        ))
    }
}

fn exchange_paths(first: &Path, second: &Path) -> std::io::Result<()> {
    #[cfg(any(target_vendor = "apple", target_os = "linux", target_os = "android"))]
    {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        renameat_with(CWD, first, CWD, second, RenameFlags::EXCHANGE).map_err(Into::into)
    }
    #[cfg(not(any(target_vendor = "apple", target_os = "linux", target_os = "android")))]
    {
        let _ = (first, second);
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "atomic exchange is unavailable",
        ))
    }
}

fn atomic_force_report(
    path: &Path,
    db: &Path,
    bytes: &[u8],
    expected: &ValidatedExistingReport,
) -> CliResult<()> {
    atomic_force_report_with_hooks(path, db, bytes, expected, || {}, || {})
}

fn atomic_force_report_with_hooks(
    path: &Path,
    db: &Path,
    bytes: &[u8],
    expected: &ValidatedExistingReport,
    before_exchange: impl FnOnce(),
    after_first_exchange: impl FnOnce(),
) -> CliResult<()> {
    expected
        .file
        .try_lock_exclusive()
        .map_err(|_| CliError("E_REPORT_OUTPUT"))?;
    reject_symlink_components(path)?;
    let parent = path.parent().ok_or(CliError("E_OUTPUT_PATH"))?;
    reject_symlink_components(parent)?;

    let current = validate_existing_report(path)?;
    if current.identity != expected.identity
        || same_file::is_same_file(path, db).map_err(|_| CliError("E_REPORT_OUTPUT"))?
    {
        return Err(CliError("E_REPORT_OUTPUT"));
    }

    let temporary = parent.join(format!(".sticker-poc-quarantine-{}.tmp", Uuid::new_v4()));
    let temporary_file = (|| -> CliResult<fs::File> {
        let mut file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(|_| CliError("E_OUTPUT_WRITE"))?;
        file.write_all(bytes)
            .map_err(|_| CliError("E_OUTPUT_WRITE"))?;
        file.sync_all().map_err(|_| CliError("E_OUTPUT_WRITE"))?;
        file.try_lock_exclusive()
            .map_err(|_| CliError("E_REPORT_OUTPUT"))?;
        file.seek(SeekFrom::Start(0))
            .map_err(|_| CliError("E_REPORT_OUTPUT"))?;
        let mut marker = vec![0; REPORT_MARKER.len()];
        file.read_exact(&mut marker)
            .map_err(|_| CliError("E_REPORT_OUTPUT"))?;
        if marker != REPORT_MARKER.as_bytes() {
            return Err(CliError("E_REPORT_OUTPUT"));
        }
        Ok(file)
    })();
    let temporary_file = match temporary_file {
        Ok(file) => file,
        Err(error) => {
            let _ = fs::remove_file(&temporary);
            return Err(error);
        }
    };
    let new_report_identity = same_file::Handle::from_file(
        temporary_file
            .try_clone()
            .map_err(|_| CliError("E_REPORT_OUTPUT"))?,
    )
    .map_err(|_| CliError("E_REPORT_OUTPUT"))?;

    before_exchange();
    if exchange_paths(&temporary, path).is_err() {
        // EXCHANGE is atomic: on failure the temporary still contains only our new report.
        let _ = fs::remove_file(&temporary);
        return Err(CliError("E_REPORT_OUTPUT"));
    }
    let _ = fs::File::open(parent).and_then(|directory| directory.sync_all());
    after_first_exchange();

    let published_is_new = validate_existing_report(path)
        .map(|report| report.identity == new_report_identity)
        .unwrap_or(false);
    let displaced_identity = validate_existing_regular(&temporary)
        .ok()
        .map(|(_, identity)| identity);
    let displaced_is_expected = displaced_identity
        .as_ref()
        .is_some_and(|identity| *identity == expected.identity)
        && validate_existing_report(&temporary).is_ok();
    if published_is_new && displaced_is_expected {
        // The only directory entry removed here is the initially validated old report.
        let old_still_expected = validate_existing_report(&temporary)
            .map(|report| report.identity == expected.identity)
            .unwrap_or(false);
        if !old_still_expected {
            return Err(CliError("E_REPORT_OUTPUT"));
        }
        fs::remove_file(&temporary).map_err(|_| CliError("E_OUTPUT_WRITE"))?;
        fs::File::open(parent)
            .and_then(|directory| directory.sync_all())
            .map_err(|_| CliError("E_OUTPUT_WRITE"))?;
        return Ok(());
    }

    // A raw filesystem writer can ignore advisory locks. Restore the displaced
    // entry atomically and only unlink the new report inode that we still lock.
    if exchange_paths(&temporary, path).is_err() {
        // The explicit quarantine path is intentionally preserved for recovery.
        return Err(CliError("E_REPORT_OUTPUT"));
    }
    let _ = fs::File::open(parent).and_then(|directory| directory.sync_all());
    let restored = displaced_identity
        .as_ref()
        .and_then(|identity| {
            validate_existing_regular(path)
                .ok()
                .map(|(_, restored)| restored == *identity)
        })
        .unwrap_or(true);
    let temporary_is_new = validate_existing_report(&temporary)
        .map(|report| report.identity == new_report_identity)
        .unwrap_or(false);
    if restored && temporary_is_new {
        let _ = fs::remove_file(&temporary);
        let _ = fs::File::open(parent).and_then(|directory| directory.sync_all());
    }
    Err(CliError("E_REPORT_OUTPUT"))
}

#[cfg(all(test, unix))]
mod unit_tests {
    use super::*;
    use std::{
        os::unix::fs::{MetadataExt, PermissionsExt},
        panic::{AssertUnwindSafe, catch_unwind},
    };

    #[test]
    fn force_publication_never_deletes_a_victim_raced_in_after_validation() {
        for (label, victim_bytes) in [
            ("non-report", b"protected victim".to_vec()),
            (
                "other-report",
                format!("{REPORT_MARKER}# Other generated report\n").into_bytes(),
            ),
        ] {
            let temp = tempfile::tempdir().unwrap();
            let root = temp.path().canonicalize().unwrap();
            let db = root.join("job.sqlite3");
            fs::write(&db, b"database identity").unwrap();
            let output = root.join("report.md");
            fs::write(&output, format!("{REPORT_MARKER}# Old report\n")).unwrap();
            let expected = validate_existing_report(&output).unwrap();
            let moved_old = root.join("moved-old-report.md");
            let victim = root.join("victim");
            fs::write(&victim, &victim_bytes).unwrap();
            let victim_identity = same_file::Handle::from_path(&victim).unwrap();

            let result = atomic_force_report_with_hooks(
                &output,
                &db,
                format!("{REPORT_MARKER}# New report\n").as_bytes(),
                &expected,
                || {
                    fs::rename(&output, &moved_old).unwrap();
                    fs::rename(&victim, &output).unwrap();
                },
                || {},
            );

            assert!(
                matches!(result, Err(CliError("E_REPORT_OUTPUT"))),
                "{label}"
            );
            assert_eq!(fs::read(&output).unwrap(), victim_bytes, "{label}");
            assert_eq!(
                same_file::Handle::from_path(&output).unwrap(),
                victim_identity,
                "{label}"
            );
            assert!(moved_old.exists(), "{label}");
        }
    }

    #[test]
    fn locked_report_inode_blocks_a_later_force_until_publication_finishes() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let db = root.join("job.sqlite3");
        fs::write(&db, b"database identity").unwrap();
        let output = root.join("report.md");
        fs::write(&output, format!("{REPORT_MARKER}# Initial report\n")).unwrap();
        let first_expected = validate_existing_report(&output).unwrap();
        let first_bytes = format!("{REPORT_MARKER}# First force\n").into_bytes();
        let second_bytes = format!("{REPORT_MARKER}# Second force wins\n").into_bytes();

        let first_result = atomic_force_report_with_hooks(
            &output,
            &db,
            &first_bytes,
            &first_expected,
            || {},
            || {
                let expected = validate_existing_report(&output).unwrap();
                let identity_before = same_file::Handle::from_path(&output).unwrap();
                let second_result = atomic_force_report(&output, &db, &second_bytes, &expected);
                assert!(matches!(second_result, Err(CliError("E_REPORT_OUTPUT"))));
                assert_eq!(fs::read(&output).unwrap(), first_bytes);
                assert_eq!(
                    same_file::Handle::from_path(&output).unwrap(),
                    identity_before
                );
            },
        );

        assert!(first_result.is_ok());
        assert_eq!(fs::read(&output).unwrap(), first_bytes);
        let second_expected = validate_existing_report(&output).unwrap();
        atomic_force_report(&output, &db, &second_bytes, &second_expected).unwrap();
        assert_eq!(fs::read(&output).unwrap(), second_bytes);
        let quarantines = fs::read_dir(&root)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                path.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with(".sticker-poc-quarantine-")
            })
            .collect::<Vec<_>>();
        assert!(quarantines.is_empty());
    }

    #[test]
    fn crash_after_staged_publication_leaves_one_reusable_link_and_no_temporary() {
        let temp = tempfile::tempdir().unwrap();
        let parent = temp.path().canonicalize().unwrap();
        let staged = parent.join("staged.png");
        let bytes = encode_static(0, false, ImageFormat::Png).unwrap();
        let fingerprint = fingerprint_bytes(&bytes).unwrap();
        let crash = catch_unwind(AssertUnwindSafe(|| {
            atomic_stage_write_with_after_publish(&staged, &bytes, || {
                panic!("simulated crash after staged publication");
            })
            .unwrap();
        }));
        assert!(crash.is_err());
        assert_eq!(fs::symlink_metadata(&staged).unwrap().nlink(), 1);
        assert_eq!(fs::read(&staged).unwrap(), bytes);
        assert!(fs::read_dir(&parent).unwrap().all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".staging-")
        }));
        validate_existing_stage(&staged, &bytes, &fingerprint).unwrap();
    }

    #[test]
    fn atomic_stage_publish_never_changes_a_raced_in_hardlink() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let external = root.join("external-marker");
        fs::write(&external, b"unchanged").unwrap();
        fs::set_permissions(&external, fs::Permissions::from_mode(0o644)).unwrap();
        let staged = root.join("staged.png");
        fs::hard_link(&external, &staged).unwrap();

        assert!(atomic_stage_write(&staged, b"new bytes").is_err());
        assert_eq!(fs::read(&external).unwrap(), b"unchanged");
        assert_eq!(
            fs::metadata(&external).unwrap().permissions().mode() & 0o777,
            0o644
        );
    }

    #[test]
    fn job_assets_creation_recovers_private_partial_directories() {
        for staged_exists in [false, true] {
            let temp = tempfile::tempdir().unwrap();
            let root = temp.path().canonicalize().unwrap();
            let db = root.join("job.sqlite3");
            let assets_root = job_assets_root(&db);
            create_private_dir(&assets_root).unwrap();
            if staged_exists {
                create_private_dir(&assets_root.join("staged")).unwrap();
            }
            let assets = create_job_assets(&db).unwrap();
            assert!(private_directory(&fs::metadata(assets.staged).unwrap()));
            assert!(private_directory(&fs::metadata(assets.snapshots).unwrap()));
        }
    }

    #[test]
    fn generated_contract_visuals_validate_individually() {
        let first_png = encode_static(0, false, ImageFormat::Png).unwrap();
        for spec in FIXTURE_CONTRACT {
            let bytes = match spec.kind {
                FixtureKind::OpaquePng => {
                    encode_static(spec.index, false, ImageFormat::Png).unwrap()
                }
                FixtureKind::TransparentPng => {
                    encode_static(spec.index, true, ImageFormat::Png).unwrap()
                }
                FixtureKind::AnimatedGif => encode_gif(spec.index).unwrap(),
                FixtureKind::AnimatedWebp => encode_animated_webp(spec.index).unwrap(),
                FixtureKind::StaticWebp { transparent } => {
                    encode_static(spec.index, transparent, ImageFormat::WebP).unwrap()
                }
                FixtureKind::Duplicate => first_png.clone(),
                FixtureKind::Corrupt => continue,
                FixtureKind::CandidateDimension => {
                    let mut bytes = Vec::new();
                    DynamicImage::ImageRgba8(draw_image(
                        spec.index,
                        false,
                        CANDIDATE_MAX_DIMENSION + 1,
                    ))
                    .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
                    .unwrap();
                    bytes
                }
                FixtureKind::CandidateBytes => {
                    let mut bytes = encode_gif(spec.index).unwrap();
                    bytes.resize(CANDIDATE_MAX_BYTES + 1, 0);
                    bytes
                }
            };
            let fingerprint = fingerprint_bytes(&bytes).unwrap();
            if validate_fixture_visual(spec, &bytes, &fingerprint).is_err() {
                let frames = decode_fixture_frames(spec.kind, &bytes).unwrap();
                for (variant, frame) in frames.iter().enumerate() {
                    let glyph_mismatch =
                        (11..21)
                            .flat_map(|y| (7..24).map(move |x| (x, y)))
                            .find(|(x, y)| {
                                let pixel = frame.get_pixel(*x, *y);
                                let white = pixel[0] >= 220
                                    && pixel[1] >= 220
                                    && pixel[2] >= 220
                                    && pixel[3] >= 220;
                                white != glyph_pixel(spec.index, *x, *y)
                            });
                    eprintln!(
                        "{} variant={variant} frames={} size={:?} corner={:?} transparent={} glyph_mismatch={glyph_mismatch:?}",
                        spec.name,
                        frames.len(),
                        frame.dimensions(),
                        frame.get_pixel(0, 0),
                        frame.pixels().any(|pixel| pixel[3] < 255)
                    );
                }
            }
            assert!(
                validate_fixture_visual(spec, &bytes, &fingerprint).is_ok(),
                "{}",
                spec.name
            );
        }
    }
}
