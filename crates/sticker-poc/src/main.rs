use clap::{Parser, Subcommand, ValueEnum};
use image::{Delay, DynamicImage, Frame, ImageFormat, Rgba, RgbaImage, codecs::gif::GifEncoder};
use macos_ax_client::{Automation, AxClient, AxCommand, ImportError, WeChatProfile, import_one};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    env, fs,
    io::{Cursor, Read, Write},
    path::{Component, Path, PathBuf},
};
use sticker_core::{ItemState, MediaFingerprint, fingerprint_bytes};
use sticker_job::{BatchAutomation, JobRunner, JobStore};
use sticker_scan::{ScannedAsset, discover_qq_personal_emoji, scan_media_tree};
use uuid::Uuid;
use webp_animation::prelude::Encoder;

const CANDIDATE_MAX_DIMENSION: u32 = 64;
const CANDIDATE_MAX_BYTES: usize = 4_096;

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
        } => report(&db, &output, sanitized),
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

#[derive(Serialize, Deserialize)]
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
    let mut files = Vec::new();
    let mut first_png = Vec::new();
    for index in 0..30 {
        let (name, bytes) = if index < 10 {
            (
                format!("opaque-{index:02}.png"),
                encode_static(index, false, ImageFormat::Png)?,
            )
        } else if index < 16 {
            (
                format!("transparent-{index:02}.png"),
                encode_static(index, true, ImageFormat::Png)?,
            )
        } else if index < 22 {
            (format!("animated-{index:02}.gif"), encode_gif(index)?)
        } else if index < 26 {
            (
                format!("animated-{index:02}.webp"),
                encode_animated_webp(index)?,
            )
        } else {
            (
                format!("static-{index:02}.webp"),
                encode_static(index, index % 2 == 0, ImageFormat::WebP)?,
            )
        };
        if index == 0 {
            first_png = bytes.clone();
        }
        atomic_write(&output.join("importable").join(&name), &bytes)?;
        files.push(ManifestFile {
            name,
            class: "unique_valid".into(),
        });
    }
    atomic_write(
        &output.join("duplicate/duplicate-of-opaque-00.png"),
        &first_png,
    )?;
    files.push(ManifestFile {
        name: "duplicate-of-opaque-00.png".into(),
        class: "strict_duplicate".into(),
    });
    atomic_write(&output.join("corrupt/corrupt.png"), b"not an image")?;
    files.push(ManifestFile {
        name: "corrupt.png".into(),
        class: "corrupt".into(),
    });
    let oversize = draw_image(30, false, CANDIDATE_MAX_DIMENSION + 1);
    let mut bytes = Vec::new();
    DynamicImage::ImageRgba8(oversize)
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
        .map_err(|_| CliError("E_FIXTURE_WRITE"))?;
    atomic_write(
        &output.join("candidate-oversize/candidate-dimension-over.png"),
        &bytes,
    )?;
    files.push(ManifestFile {
        name: "candidate-dimension-over.png".into(),
        class: "candidate_oversize".into(),
    });
    let mut huge_gif = encode_gif(31)?;
    huge_gif.resize(CANDIDATE_MAX_BYTES + 1, 0);
    atomic_write(
        &output.join("candidate-oversize/candidate-bytes-over.gif"),
        &huge_gif,
    )?;
    files.push(ManifestFile {
        name: "candidate-bytes-over.gif".into(),
        class: "candidate_oversize".into(),
    });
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
    const FONT: [[u8; 5]; 10] = [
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
    for (row, bits) in FONT[digit].into_iter().enumerate() {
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
            encoder
                .encode_frame(Frame::from_parts(
                    draw_image_variant(index, true, 32, offset),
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
    {
        return Err(CliError("E_PREFLIGHT"));
    }
    validate_fixture_layout(&input, &manifest)?;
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
    for entry in &manifest.files {
        if Path::new(&entry.name).components().count() != 1
            || !matches!(
                Path::new(&entry.name).components().next(),
                Some(Component::Normal(_))
            )
        {
            return Err(CliError("E_PREFLIGHT"));
        }
        let directory = match entry.class.as_str() {
            "unique_valid" => "importable",
            "strict_duplicate" => "duplicate",
            "corrupt" => "corrupt",
            "candidate_oversize" => "candidate-oversize",
            _ => return Err(CliError("E_PREFLIGHT")),
        };
        let class_root = safe_child(&input, directory)?;
        let path = safe_child(&class_root, &entry.name)?;
        let bytes = fs::read(path).map_err(|_| CliError("E_PREFLIGHT"))?;
        let fingerprint = match fingerprint_bytes(&bytes) {
            Ok(value) => value,
            Err(_) if entry.class == "corrupt" => {
                corrupt += 1;
                continue;
            }
            Err(_) => return Err(CliError("E_PREFLIGHT")),
        };
        match entry.class.as_str() {
            "unique_valid" => {
                if fingerprint.width > manifest.candidate_max_dimension
                    || fingerprint.height > manifest.candidate_max_dimension
                    || bytes.len() > manifest.candidate_max_bytes
                {
                    return Err(CliError("E_PREFLIGHT"));
                }
                match (fingerprint.format.as_str(), fingerprint.frame_count) {
                    ("png", 1) => {
                        let image = image::load_from_memory(&bytes)
                            .map_err(|_| CliError("E_PREFLIGHT"))?
                            .to_rgba8();
                        if image.pixels().any(|pixel| pixel[3] < 255) {
                            transparent_png += 1;
                        } else {
                            opaque_png += 1;
                        }
                        if entry.name == "opaque-00.png" {
                            first_png_bytes = Some(bytes.clone());
                        }
                    }
                    ("gif", 2) => animated_gif += 1,
                    ("webp", 2) => animated_webp += 1,
                    ("webp", 1) => static_webp += 1,
                    _ => return Err(CliError("E_PREFLIGHT")),
                }
                if hashes.insert(fingerprint.sha256, 1).is_some() {
                    return Err(CliError("E_PREFLIGHT"));
                }
            }
            "strict_duplicate" => {
                if first_png_bytes.as_deref() != Some(bytes.as_slice()) {
                    return Err(CliError("E_PREFLIGHT"));
                }
            }
            "candidate_oversize" => {
                let dimension = fingerprint.width > manifest.candidate_max_dimension
                    || fingerprint.height > manifest.candidate_max_dimension;
                let byte_size = bytes.len() > manifest.candidate_max_bytes;
                match entry.name.as_str() {
                    "candidate-dimension-over.png" if dimension && !byte_size => {
                        dimension_oversize += 1
                    }
                    "candidate-bytes-over.gif" if byte_size && !dimension => bytes_oversize += 1,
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

fn validate_fixture_layout(input: &Path, manifest: &Manifest) -> CliResult<()> {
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

    for (directory, class, expected_count) in [
        ("importable", "unique_valid", 30),
        ("duplicate", "strict_duplicate", 1),
        ("corrupt", "corrupt", 1),
        ("candidate-oversize", "candidate_oversize", 2),
    ] {
        let expected: HashSet<&str> = manifest
            .files
            .iter()
            .filter(|entry| entry.class == class)
            .map(|entry| entry.name.as_str())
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
    atomic_json(&output, &public_snapshot(assets))?;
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
    let db_parent = db.parent().ok_or(CliError("E_OUTPUT_PATH"))?;
    fs::create_dir_all(db_parent).map_err(|_| CliError("E_JOB_DB"))?;
    reject_symlink_components(db_parent)?;
    let staged_assets = stage_source_assets(source.assets, &qq_media, &db_parent.join("staged"))?;
    let (profile, client) = profile_check(profile_path, ProfileStage::Ready)?;
    let store = JobStore::open(&db).map_err(|_| CliError("E_JOB_DB"))?;
    for (fingerprint, staged) in staged_assets {
        store
            .create_item(
                &fingerprint.sha256,
                staged.to_str().ok_or(CliError("E_QQ_SCAN"))?,
                ItemState::Queued,
            )
            .map_err(|_| CliError("E_JOB_DB"))?;
    }
    let snapshots = db
        .parent()
        .ok_or(CliError("E_OUTPUT_PATH"))?
        .join("snapshots");
    let mut automation = LiveAutomation {
        client,
        profile,
        wechat_root: &wechat_root,
    };
    let exit = JobRunner::new(&store, snapshots, &mut automation)
        .run(stop_after)
        .map_err(map_runner)?;
    match exit {
        sticker_job::BatchExit::Complete => println!("batch_complete"),
        sticker_job::BatchExit::StoppedAfter(count) => println!("batch_stopped_after={count}"),
    }
    Ok(())
}

fn stage_source_assets(
    assets: Vec<PublicAsset>,
    qq_media: &Path,
    staged_dir: &Path,
) -> CliResult<Vec<(MediaFingerprint, PathBuf)>> {
    ensure_staged_dir(staged_dir)?;
    let mut staged_assets = Vec::with_capacity(assets.len());
    for asset in assets {
        let source = safe_relative_join(qq_media, &asset.relative_path)?;
        let bytes = fs::read(source).map_err(|_| CliError("E_SOURCE_CHANGED"))?;
        let fingerprint = fingerprint_bytes(&bytes).map_err(|_| CliError("E_SOURCE_CHANGED"))?;
        if fingerprint != asset.fingerprint {
            return Err(CliError("E_SOURCE_CHANGED"));
        }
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
    let parent = path.parent().ok_or(CliError("E_STAGING"))?;
    reject_symlink_components(parent)?;
    let temporary = parent.join(format!(".staging-{}.tmp", Uuid::new_v4()));
    let result = (|| -> std::io::Result<()> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        match fs::hard_link(&temporary, path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
        fs::remove_file(&temporary)?;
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
        Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => Ok(()),
        Ok(_) => Err(CliError("E_STAGING")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir(path).map_err(|_| CliError("E_STAGING"))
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
        use std::os::unix::fs::MetadataExt;
        if metadata.nlink() != 1 {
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
        use std::os::unix::fs::MetadataExt;
        if opened_metadata.nlink() != 1 {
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
    qq_root: &Path,
    wechat_root: &Path,
    profile_path: &Path,
    db: &Path,
) -> CliResult<()> {
    let db = safe_output_file(db, false)?;
    if !db.is_file() {
        return Err(CliError("E_JOB_DB_NOT_FOUND"));
    }
    let _qq_media = discover_qq_personal_emoji(qq_root)
        .map_err(|_| CliError("E_QQ_SCAN"))?
        .canonicalize()
        .map_err(|_| CliError("E_QQ_SCAN"))?;
    let wechat_root = safe_input_dir(wechat_root)?;
    let store = JobStore::open_existing(&db).map_err(|_| CliError("E_JOB_DB"))?;
    validate_job_sources(
        &store,
        &db.parent().ok_or(CliError("E_OUTPUT_PATH"))?.join("staged"),
    )?;
    let (profile, client) = profile_check(profile_path, ProfileStage::Ready)?;
    let snapshots = db
        .parent()
        .ok_or(CliError("E_OUTPUT_PATH"))?
        .join("snapshots");
    let mut automation = LiveAutomation {
        client,
        profile,
        wechat_root: &wechat_root,
    };
    JobRunner::new(&store, snapshots, &mut automation)
        .resume()
        .map_err(map_runner)?;
    println!("batch_complete");
    Ok(())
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

fn report(db: &Path, output: &Path, sanitized: bool) -> CliResult<()> {
    let output = safe_output_file(output, sanitized)?;
    let db = safe_existing_db(db)?;
    let store = JobStore::open_read_only(&db).map_err(|_| CliError("E_JOB_DB"))?;
    let mut counts = BTreeMap::new();
    for item in store.all_items().map_err(|_| CliError("E_JOB_DB"))? {
        *counts.entry(item.state.as_str()).or_insert(0usize) += 1;
    }
    let mut text = String::from("# Sticker PoC report\n\nSanitized: yes\n\n");
    for (state, count) in counts {
        text.push_str(&format!("- {state}: {count}\n"));
    }
    atomic_write(&output, text.as_bytes())?;
    println!("report_complete");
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
