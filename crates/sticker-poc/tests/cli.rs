use assert_cmd::Command;
use image::{
    AnimationDecoder, Delay, Frame,
    codecs::{gif::GifDecoder, gif::GifEncoder, webp::WebPDecoder},
};
use predicates::prelude::*;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{BufReader, Cursor},
    path::{Path, PathBuf},
    process::{Command as ProcessCommand, Stdio},
    time::Duration,
};
use sticker_core::ItemState;
use sticker_job::{JobStore, NewItem};
use tempfile::tempdir;

fn poc() -> Command {
    Command::cargo_bin("sticker-poc").unwrap()
}

fn relative_to_repo(path: &Path) -> String {
    path.strip_prefix(repo())
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn poc_output(name: &str) -> PathBuf {
    repo().join("target/poc").join(name)
}

fn unique_poc(stem: &str, extension: &str) -> PathBuf {
    poc_output(&format!("{stem}-{}.{}", uuid::Uuid::new_v4(), extension))
}

fn job_assets_root(db: &Path) -> PathBuf {
    db.with_extension(format!(
        "{}.assets",
        db.extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("job")
    ))
}

fn create_test_job_assets(db: &Path) {
    let root = job_assets_root(db);
    for directory in [&root, &root.join("staged"), &root.join("snapshots")] {
        fs::create_dir_all(directory).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(directory, fs::Permissions::from_mode(0o700)).unwrap();
        }
    }
}

fn make_png(path: &Path, color: [u8; 4]) {
    image::RgbaImage::from_pixel(8, 8, image::Rgba(color))
        .save(path)
        .unwrap();
}

#[test]
fn output_path_escape_has_fixed_error_code() {
    let temp = tempdir().unwrap();
    poc()
        .args([
            "generate-fixtures",
            "--output",
            temp.path().to_str().unwrap(),
            "--valid-count",
            "30",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("E_OUTPUT_PATH"))
        .stderr(predicate::str::contains(temp.path().to_str().unwrap()).not());
}

#[test]
fn generated_fixture_set_has_exact_classification() {
    let output = unique_poc("cli-fixtures", "dir");
    let output_arg = relative_to_repo(&output);
    poc()
        .args([
            "generate-fixtures",
            "--output",
            &output_arg,
            "--valid-count",
            "30",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains(output.to_string_lossy().as_ref()).not());
    let manifest: Value =
        serde_json::from_slice(&fs::read(output.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["unique_valid"], 30);
    assert_eq!(manifest["strict_duplicate_groups"], 1);
    assert_eq!(manifest["corrupt"], 1);
    assert_eq!(manifest["candidate_oversize"], 2);
    assert_eq!(manifest["files"].as_array().unwrap().len(), 34);
    assert_eq!(manifest["fixture_thresholds_are_candidate_only"], true);
    assert_eq!(fs::read_dir(output.join("importable")).unwrap().count(), 30);
    assert_eq!(fs::read_dir(output.join("duplicate")).unwrap().count(), 1);
    assert_eq!(fs::read_dir(output.join("corrupt")).unwrap().count(), 1);
    assert_eq!(
        fs::read_dir(output.join("candidate-oversize"))
            .unwrap()
            .count(),
        2
    );
    let numbered_00 = image::open(output.join("importable/opaque-00.png"))
        .unwrap()
        .to_rgba8();
    let numbered_01 = image::open(output.join("importable/opaque-01.png"))
        .unwrap()
        .to_rgba8();
    let number_region = |image: &image::RgbaImage| {
        (11..21)
            .flat_map(|y| (7..24).map(move |x| image.get_pixel(x, y) == &image::Rgba([255; 4])))
            .collect::<Vec<_>>()
    };
    assert_ne!(number_region(&numbered_00), number_region(&numbered_01));

    poc()
        .args([
            "generate-fixtures",
            "--output",
            &output_arg,
            "--valid-count",
            "30",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("E_OUTPUT_NOT_EMPTY"));

    poc()
        .args(["preflight-fixtures", "--input", &output_arg])
        .assert()
        .success()
        .stdout(predicate::str::contains("unique_valid=30"))
        .stdout(predicate::str::contains("duplicate_groups=1"))
        .stdout(predicate::str::contains("corrupt=1"))
        .stdout(predicate::str::contains("candidate_oversize=2"));

    fs::write(output.join("importable/stale.png"), b"stale").unwrap();
    poc()
        .args(["preflight-fixtures", "--input", &output_arg])
        .assert()
        .failure()
        .stderr(predicate::str::contains("E_PREFLIGHT"));
}

fn collect_files(root: &Path, current: &Path, result: &mut BTreeMap<PathBuf, Vec<u8>>) {
    for entry in fs::read_dir(current).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            collect_files(root, &entry.path(), result);
        } else {
            result.insert(
                entry.path().strip_prefix(root).unwrap().to_path_buf(),
                fs::read(entry.path()).unwrap(),
            );
        }
    }
}

fn duplicate_first_webp_animation_frame(bytes: &[u8]) -> Vec<u8> {
    assert_eq!(&bytes[0..4], b"RIFF");
    assert_eq!(&bytes[8..12], b"WEBP");
    let mut frames = Vec::new();
    let mut offset = 12;
    while offset + 8 <= bytes.len() {
        let size = u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().unwrap()) as usize;
        let end = offset + 8 + size + (size % 2);
        assert!(end <= bytes.len());
        if &bytes[offset..offset + 4] == b"ANMF" {
            frames.push((offset, end));
        }
        offset = end;
    }
    assert_eq!(frames.len(), 2);
    let (first_start, first_end) = frames[0];
    let (second_start, second_end) = frames[1];
    let mut result = Vec::new();
    result.extend_from_slice(&bytes[..second_start]);
    result.extend_from_slice(&bytes[first_start..first_end]);
    result.extend_from_slice(&bytes[second_end..]);
    let riff_size = u32::try_from(result.len() - 8).unwrap().to_le_bytes();
    result[4..8].copy_from_slice(&riff_size);
    result
}

#[test]
fn fixture_generation_is_deterministic_across_fresh_directories() {
    let first = unique_poc("deterministic-a", "dir");
    let second = unique_poc("deterministic-b", "dir");
    for output in [&first, &second] {
        poc()
            .args([
                "generate-fixtures",
                "--output",
                output.to_str().unwrap(),
                "--valid-count",
                "30",
            ])
            .assert()
            .success();
    }
    let mut left = BTreeMap::new();
    let mut right = BTreeMap::new();
    collect_files(&first, &first, &mut left);
    collect_files(&second, &second, &mut right);
    assert_eq!(left, right);
}

fn generate_fixture_directory(stem: &str) -> PathBuf {
    let output = unique_poc(stem, "dir");
    poc()
        .args([
            "generate-fixtures",
            "--output",
            output.to_str().unwrap(),
            "--valid-count",
            "30",
        ])
        .assert()
        .success();
    output
}

#[test]
fn preflight_rejects_manifest_and_file_renamed_together() {
    let output = generate_fixture_directory("renamed-contract");
    fs::rename(
        output.join("importable/static-29.webp"),
        output.join("importable/renamed-29.webp"),
    )
    .unwrap();
    let manifest_path = output.join("manifest.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
    let entry = manifest["files"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|entry| entry["name"] == "static-29.webp")
        .unwrap();
    entry["name"] = Value::String("renamed-29.webp".into());
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();
    poc()
        .args(["preflight-fixtures", "--input", output.to_str().unwrap()])
        .assert()
        .failure()
        .stderr(predicate::str::contains("E_PREFLIGHT"));
}

#[test]
fn preflight_rejects_a_valid_image_without_the_fixed_number_and_color_block() {
    let output = generate_fixture_directory("visual-contract");
    image::RgbaImage::from_pixel(32, 32, image::Rgba([3, 4, 5, 255]))
        .save(output.join("importable/opaque-01.png"))
        .unwrap();
    poc()
        .args(["preflight-fixtures", "--input", output.to_str().unwrap()])
        .assert()
        .failure()
        .stderr(predicate::str::contains("E_PREFLIGHT"));
}

#[test]
fn preflight_enforces_fixed_alpha_dimensions_and_background_color() {
    let alpha_output = generate_fixture_directory("alpha-contract");
    let alpha_path = alpha_output.join("importable/transparent-10.png");
    let mut alpha_image = image::open(&alpha_path).unwrap().to_rgba8();
    for pixel in alpha_image.pixels_mut() {
        pixel[3] = 255;
    }
    alpha_image.save(&alpha_path).unwrap();
    poc()
        .args([
            "preflight-fixtures",
            "--input",
            alpha_output.to_str().unwrap(),
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("E_PREFLIGHT"));

    let dimension_output = generate_fixture_directory("dimension-contract");
    let dimension_path = dimension_output.join("importable/opaque-03.png");
    let original = image::open(&dimension_path).unwrap().to_rgba8();
    let mut expanded = image::RgbaImage::from_pixel(33, 33, image::Rgba([0, 0, 0, 255]));
    image::imageops::replace(&mut expanded, &original, 0, 0);
    expanded.save(&dimension_path).unwrap();
    poc()
        .args([
            "preflight-fixtures",
            "--input",
            dimension_output.to_str().unwrap(),
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("E_PREFLIGHT"));

    let color_output = generate_fixture_directory("color-contract");
    let color_path = color_output.join("importable/opaque-02.png");
    let mut color_image = image::open(&color_path).unwrap().to_rgba8();
    for pixel in color_image.pixels_mut() {
        if *pixel != image::Rgba([255, 255, 255, 255]) {
            *pixel = image::Rgba([7, 8, 9, 255]);
        }
    }
    color_image.save(&color_path).unwrap();
    poc()
        .args([
            "preflight-fixtures",
            "--input",
            color_output.to_str().unwrap(),
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("E_PREFLIGHT"));
}

#[test]
fn preflight_rejects_two_frame_animations_with_identical_visual_frames() {
    let gif_output = generate_fixture_directory("gif-frame-contract");
    let gif_path = gif_output.join("importable/animated-16.gif");
    let gif_frames = GifDecoder::new(BufReader::new(Cursor::new(fs::read(&gif_path).unwrap())))
        .unwrap()
        .into_frames()
        .collect_frames()
        .unwrap();
    let first = gif_frames[0].buffer().clone();
    let mut gif_bytes = Vec::new();
    {
        let mut encoder = GifEncoder::new(&mut gif_bytes);
        for _ in 0..2 {
            encoder
                .encode_frame(Frame::from_parts(
                    first.clone(),
                    0,
                    0,
                    Delay::from_numer_denom_ms(100, 1),
                ))
                .unwrap();
        }
    }
    fs::write(&gif_path, gif_bytes).unwrap();
    assert_eq!(
        sticker_core::fingerprint_bytes(&fs::read(&gif_path).unwrap())
            .unwrap()
            .frame_count,
        2
    );
    poc()
        .args([
            "preflight-fixtures",
            "--input",
            gif_output.to_str().unwrap(),
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("E_PREFLIGHT"));

    let webp_output = generate_fixture_directory("webp-frame-contract");
    let webp_path = webp_output.join("importable/animated-22.webp");
    let webp_bytes = duplicate_first_webp_animation_frame(&fs::read(&webp_path).unwrap());
    fs::write(&webp_path, webp_bytes).unwrap();
    assert_eq!(
        sticker_core::fingerprint_bytes(&fs::read(&webp_path).unwrap())
            .unwrap()
            .frame_count,
        2
    );
    let webp_frames = WebPDecoder::new(BufReader::new(Cursor::new(fs::read(&webp_path).unwrap())))
        .unwrap()
        .into_frames()
        .collect_frames()
        .unwrap();
    assert_eq!(webp_frames[0].buffer(), webp_frames[1].buffer());
    poc()
        .args([
            "preflight-fixtures",
            "--input",
            webp_output.to_str().unwrap(),
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("E_PREFLIGHT"));
}

#[test]
fn qq_and_wechat_scans_are_read_only_and_redacted() {
    let temp = tempdir().unwrap();
    let qq_root = temp.path().join("qq");
    let ori = qq_root.join("account/nt_data/Emoji/personal_emoji/Ori");
    fs::create_dir_all(&ori).unwrap();
    make_png(&ori.join("source.png"), [10, 20, 30, 255]);
    let qq_output = unique_poc("qq-cli-snapshot", "json");
    poc()
        .args([
            "qq-scan",
            "--root",
            qq_root.to_str().unwrap(),
            "--output",
            qq_output.to_str().unwrap(),
        ])
        .assert()
        .success();
    assert!(ori.join("source.png").exists());
    let qq_json = fs::read_to_string(&qq_output).unwrap();
    assert!(qq_json.contains("source.png"));
    assert!(!qq_json.contains(temp.path().to_str().unwrap()));
    assert!(
        regex_like_full_hash(&qq_json),
        "ignored local snapshots retain exact fingerprints"
    );

    let wechat_root = temp.path().join("wechat");
    fs::create_dir_all(&wechat_root).unwrap();
    make_png(&wechat_root.join("target.png"), [30, 20, 10, 255]);
    let wechat_output = unique_poc("wechat-cli-snapshot", "json");
    poc()
        .args([
            "wechat-snapshot",
            "--root",
            wechat_root.to_str().unwrap(),
            "--output",
            wechat_output.to_str().unwrap(),
        ])
        .assert()
        .success();
    let wechat_json = fs::read_to_string(&wechat_output).unwrap();
    assert!(wechat_json.contains("target.png"));
    assert!(!wechat_json.contains(temp.path().to_str().unwrap()));
    assert!(regex_like_full_hash(&wechat_json));
}

fn regex_like_full_hash(text: &str) -> bool {
    text.as_bytes()
        .windows(64)
        .any(|window| window.iter().all(u8::is_ascii_hexdigit))
}

#[test]
fn report_requires_poc_output_unless_sanitized_and_never_leaks_items() {
    let db = unique_poc("report-job", "sqlite3");
    JobStore::initialize(
        &db,
        &[NewItem {
            source_sha256: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
                .into(),
            staged_path: "/private/account/secret-file.png".into(),
        }],
    )
    .unwrap();
    let temp = tempdir().unwrap();
    let forbidden = temp.path().join("report.md");
    poc()
        .args([
            "report",
            "--db",
            db.to_str().unwrap(),
            "--output",
            forbidden.to_str().unwrap(),
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("E_OUTPUT_PATH"));

    let sanitized = repo().join(format!(
        "target/sanitized-cli-report-{}.md",
        uuid::Uuid::new_v4()
    ));
    poc()
        .args([
            "report",
            "--db",
            db.to_str().unwrap(),
            "--output",
            sanitized.to_str().unwrap(),
            "--sanitized",
        ])
        .assert()
        .success();
    let report = fs::read_to_string(&sanitized).unwrap();
    assert!(report.contains("Queued: 1"));
    assert!(!report.contains("private"));
    assert!(!report.contains("secret-file"));
    assert!(!regex_like_full_hash(&report));
}

fn initialized_report_db(name: &str) -> PathBuf {
    let db = poc_output(name);
    if db.exists() {
        fs::remove_file(&db).unwrap();
    }
    JobStore::initialize(
        &db,
        &[NewItem {
            source_sha256: "report-sha".into(),
            staged_path: "/report/staged.png".into(),
        }],
    )
    .unwrap();
    db
}

#[test]
fn report_never_overwrites_database_path_or_inode() {
    let same = initialized_report_db(&format!("report-same-{}.sqlite3", uuid::Uuid::new_v4()));
    let before = fs::read(&same).unwrap();
    poc()
        .args([
            "report",
            "--db",
            same.to_str().unwrap(),
            "--output",
            same.to_str().unwrap(),
            "--force",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("E_REPORT_OUTPUT"));
    assert_eq!(fs::read(&same).unwrap(), before);
    let alias = same.strip_prefix(repo()).unwrap().to_path_buf();
    poc()
        .args([
            "report",
            "--db",
            same.to_str().unwrap(),
            "--output",
            alias.to_str().unwrap(),
            "--force",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("E_REPORT_OUTPUT"));
    assert_eq!(fs::read(&same).unwrap(), before);

    let hardlink_db =
        initialized_report_db(&format!("report-link-{}.sqlite3", uuid::Uuid::new_v4()));
    let hardlink = unique_poc("report-link", "md");
    if hardlink.exists() {
        fs::remove_file(&hardlink).unwrap();
    }
    fs::hard_link(&hardlink_db, &hardlink).unwrap();
    let before = fs::read(&hardlink_db).unwrap();
    poc()
        .args([
            "report",
            "--db",
            hardlink_db.to_str().unwrap(),
            "--output",
            hardlink.to_str().unwrap(),
            "--force",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("E_REPORT_OUTPUT"));
    assert_eq!(fs::read(&hardlink_db).unwrap(), before);
    assert!(
        hardlink.exists(),
        "failed force publication must preserve the old entry"
    );
    assert!(same_file::is_same_file(&hardlink_db, &hardlink).unwrap());
}

#[test]
fn report_force_only_replaces_generated_versioned_reports() {
    let db = initialized_report_db(&format!("report-force-{}.sqlite3", uuid::Uuid::new_v4()));
    let arbitrary = unique_poc("report-arbitrary", "md");
    let lookalike = "# Sticker PoC report\n\nSanitized: yes\n";
    fs::write(&arbitrary, lookalike).unwrap();
    poc()
        .args([
            "report",
            "--db",
            db.to_str().unwrap(),
            "--output",
            arbitrary.to_str().unwrap(),
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("E_REPORT_OUTPUT_EXISTS"));
    assert_eq!(fs::read_to_string(&arbitrary).unwrap(), lookalike);

    poc()
        .args([
            "report",
            "--db",
            db.to_str().unwrap(),
            "--output",
            arbitrary.to_str().unwrap(),
            "--force",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("E_REPORT_OUTPUT"));
    assert_eq!(fs::read_to_string(&arbitrary).unwrap(), lookalike);

    let generated = unique_poc("report-generated", "md");
    poc()
        .args([
            "report",
            "--db",
            db.to_str().unwrap(),
            "--output",
            generated.to_str().unwrap(),
        ])
        .assert()
        .success();
    let first_identity = same_file::Handle::from_path(&generated).unwrap();
    poc()
        .args([
            "report",
            "--db",
            db.to_str().unwrap(),
            "--output",
            generated.to_str().unwrap(),
            "--force",
        ])
        .assert()
        .success();
    assert!(
        fs::read_to_string(&generated)
            .unwrap()
            .starts_with("<!-- sticker-poc-report schema=1 sanitized=true -->")
    );
    assert_ne!(
        same_file::Handle::from_path(&generated).unwrap(),
        first_identity,
        "force publication must atomically replace the validated old report"
    );

    let forced_fresh = unique_poc("report-force-create-new", "md");
    poc()
        .args([
            "report",
            "--db",
            db.to_str().unwrap(),
            "--output",
            forced_fresh.to_str().unwrap(),
            "--force",
        ])
        .assert()
        .success();
    assert!(
        fs::read_to_string(forced_fresh)
            .unwrap()
            .starts_with("<!-- sticker-poc-report schema=1 sanitized=true -->")
    );
}

#[test]
fn report_force_respects_an_inode_lock_across_processes() {
    let db = initialized_report_db(&format!(
        "report-force-lock-{}.sqlite3",
        uuid::Uuid::new_v4()
    ));
    let output = unique_poc("report-force-lock", "md");
    poc()
        .args([
            "report",
            "--db",
            db.to_str().unwrap(),
            "--output",
            output.to_str().unwrap(),
        ])
        .assert()
        .success();

    let before_bytes = fs::read(&output).unwrap();
    let before_identity = same_file::Handle::from_path(&output).unwrap();
    let locked_report = fs::OpenOptions::new().read(true).open(&output).unwrap();
    fs2::FileExt::try_lock_exclusive(&locked_report).unwrap();

    poc()
        .args([
            "report",
            "--db",
            db.to_str().unwrap(),
            "--output",
            output.to_str().unwrap(),
            "--force",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("E_REPORT_OUTPUT"));
    assert_eq!(fs::read(&output).unwrap(), before_bytes);
    assert_eq!(
        same_file::Handle::from_path(&output).unwrap(),
        before_identity
    );

    fs2::FileExt::unlock(&locked_report).unwrap();
    drop(locked_report);
    let store = JobStore::open_existing(&db).unwrap();
    let item = store.all_items().unwrap().remove(0);
    store
        .mark_import_started(item.id, "/snapshot.json", br#"{}"#)
        .unwrap();
    poc()
        .args([
            "report",
            "--db",
            db.to_str().unwrap(),
            "--output",
            output.to_str().unwrap(),
            "--force",
        ])
        .assert()
        .success();
    let after_bytes = fs::read(&output).unwrap();
    assert_ne!(after_bytes, before_bytes);
    assert!(
        String::from_utf8(after_bytes)
            .unwrap()
            .contains("Importing: 1")
    );
    assert_ne!(
        same_file::Handle::from_path(&output).unwrap(),
        before_identity
    );
}

#[test]
fn report_force_never_replaces_job_lock_or_asset_evidence() {
    let db = unique_poc("reserved-report-job", "sqlite3");
    JobStore::initialize(
        &db,
        &[NewItem {
            source_sha256: "source".into(),
            staged_path: "/staged.png".into(),
        }],
    )
    .unwrap();
    create_test_job_assets(&db);
    let lock = db.with_extension("sqlite3.lock");
    let lock_file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&lock)
        .unwrap();
    fs2::FileExt::try_lock_exclusive(&lock_file).unwrap();
    let staged = job_assets_root(&db).join("staged/evidence.png");
    let snapshot = job_assets_root(&db).join("snapshots/evidence.json");
    fs::write(&staged, b"staged-evidence").unwrap();
    fs::write(&snapshot, b"snapshot-evidence").unwrap();

    for (output, expected) in [
        (&lock, b"".as_slice()),
        (&staged, b"staged-evidence".as_slice()),
        (&snapshot, b"snapshot-evidence".as_slice()),
    ] {
        let before = if output == &lock {
            fs::read(output).unwrap()
        } else {
            expected.to_vec()
        };
        poc()
            .args([
                "report",
                "--db",
                db.to_str().unwrap(),
                "--output",
                output.to_str().unwrap(),
                "--force",
            ])
            .assert()
            .failure()
            .stderr(predicate::str::contains("E_REPORT_OUTPUT"));
        assert_eq!(fs::read(output).unwrap(), before);
    }

    poc()
        .args([
            "resume",
            "--qq-root",
            "/missing",
            "--wechat-root",
            "/missing",
            "--profile",
            "/missing",
            "--db",
            db.to_str().unwrap(),
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("E_JOB_LOCKED"));
}

#[test]
fn report_force_never_replaces_another_jobs_database_lock_or_evidence() {
    let source_db = unique_poc("cross-job-report-source", "sqlite3");
    let protected_db = unique_poc("cross-job-report-protected", "sqlite3");
    for db in [&source_db, &protected_db] {
        JobStore::initialize(
            db,
            &[NewItem {
                source_sha256: "source".into(),
                staged_path: "/staged.png".into(),
            }],
        )
        .unwrap();
    }
    create_test_job_assets(&protected_db);
    let protected_lock = protected_db.with_extension("sqlite3.lock");
    let protected_lock_file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&protected_lock)
        .unwrap();
    fs2::FileExt::try_lock_exclusive(&protected_lock_file).unwrap();
    let protected_staged = job_assets_root(&protected_db).join("staged/evidence.png");
    let protected_snapshot = job_assets_root(&protected_db).join("snapshots/evidence.json");
    fs::write(&protected_staged, b"staged-evidence").unwrap();
    fs::write(&protected_snapshot, b"snapshot-evidence").unwrap();

    for output in [
        &protected_db,
        &protected_lock,
        &protected_staged,
        &protected_snapshot,
    ] {
        let before_bytes = fs::read(output).unwrap();
        let before_identity = same_file::Handle::from_path(output).unwrap();
        poc()
            .args([
                "report",
                "--db",
                source_db.to_str().unwrap(),
                "--output",
                output.to_str().unwrap(),
                "--force",
            ])
            .assert()
            .failure()
            .stderr(predicate::str::contains("E_REPORT_OUTPUT"));
        assert_eq!(fs::read(output).unwrap(), before_bytes);
        assert_eq!(
            same_file::Handle::from_path(output).unwrap(),
            before_identity
        );
    }

    poc()
        .args([
            "resume",
            "--qq-root",
            "/missing",
            "--wechat-root",
            "/missing",
            "--profile",
            "/missing",
            "--db",
            protected_db.to_str().unwrap(),
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("E_JOB_LOCKED"));
}

#[test]
fn scans_create_new_outputs_without_replacing_job_or_lock_files() {
    let temp = tempdir().unwrap();
    let qq_root = temp.path().join("qq");
    let ori = qq_root.join("account/nt_data/Emoji/personal_emoji/Ori");
    fs::create_dir_all(&ori).unwrap();
    make_png(&ori.join("qq.png"), [1, 3, 5, 255]);
    let wechat = temp.path().join("wechat");
    fs::create_dir(&wechat).unwrap();
    make_png(&wechat.join("wechat.png"), [2, 4, 6, 255]);

    for command in ["qq-scan", "wechat-snapshot"] {
        for target_kind in ["db", "lock"] {
            let db = unique_poc(&format!("scan-{command}-{target_kind}"), "sqlite3");
            JobStore::initialize(
                &db,
                &[NewItem {
                    source_sha256: "source".into(),
                    staged_path: "/staged.png".into(),
                }],
            )
            .unwrap();
            let output = if target_kind == "db" {
                db.clone()
            } else {
                let lock = db.with_extension("sqlite3.lock");
                fs::write(&lock, b"lock-marker").unwrap();
                lock
            };
            let before_bytes = fs::read(&output).unwrap();
            let before_identity = same_file::Handle::from_path(&output).unwrap();
            poc()
                .args([
                    command,
                    "--root",
                    if command == "qq-scan" {
                        qq_root.to_str().unwrap()
                    } else {
                        wechat.to_str().unwrap()
                    },
                    "--output",
                    output.to_str().unwrap(),
                ])
                .assert()
                .failure()
                .stderr(predicate::str::contains("E_OUTPUT_WRITE"));
            assert_eq!(fs::read(&output).unwrap(), before_bytes);
            assert_eq!(
                same_file::Handle::from_path(&output).unwrap(),
                before_identity
            );
        }

        let fresh = unique_poc(&format!("fresh-{command}"), "json");
        poc()
            .args([
                command,
                "--root",
                if command == "qq-scan" {
                    qq_root.to_str().unwrap()
                } else {
                    wechat.to_str().unwrap()
                },
                "--output",
                fresh.to_str().unwrap(),
            ])
            .assert()
            .success();
    }
}

#[test]
fn run_and_resume_fail_closed_before_real_automation() {
    let temp = tempdir().unwrap();
    let qq_root = temp.path().join("qq");
    let ori = qq_root.join("account/nt_data/Emoji/personal_emoji/Ori");
    fs::create_dir_all(&ori).unwrap();
    make_png(&ori.join("source.png"), [1, 2, 3, 255]);
    let source_snapshot = unique_poc("batch-source", "json");
    poc()
        .args([
            "qq-scan",
            "--root",
            qq_root.to_str().unwrap(),
            "--output",
            source_snapshot.to_str().unwrap(),
        ])
        .assert()
        .success();
    let wechat = temp.path().join("wechat");
    fs::create_dir_all(&wechat).unwrap();
    let profile = repo().join("profiles/wechat/4.1.10-zh-Hans.json");
    let db = unique_poc("batch-no-helper", "sqlite3");
    for command in ["run-batch", "resume"] {
        if command == "resume" {
            let named = fs::read_dir(job_assets_root(&db).join("staged"))
                .unwrap()
                .next()
                .unwrap()
                .unwrap()
                .path();
            let fingerprint = sticker_core::fingerprint_bytes(&fs::read(&named).unwrap()).unwrap();
            JobStore::initialize(
                &db,
                &[NewItem {
                    source_sha256: fingerprint.sha256,
                    staged_path: named.to_string_lossy().into_owned(),
                }],
            )
            .unwrap();
        }
        let mut args = vec![command, "--qq-root", qq_root.to_str().unwrap()];
        if command == "run-batch" {
            args.extend(["--source-snapshot", source_snapshot.to_str().unwrap()]);
        }
        args.extend([
            "--wechat-root",
            wechat.to_str().unwrap(),
            "--profile",
            profile.to_str().unwrap(),
            "--db",
            db.to_str().unwrap(),
        ]);
        poc()
            .env_remove("STICKER_POC_AX_HELPER")
            .args(args)
            .assert()
            .failure()
            .stderr(predicate::str::contains("E_AX_PERMISSION"));
    }
}

#[cfg(unix)]
#[test]
fn run_batch_reuses_exact_private_staging_after_profile_gate_failure() {
    use std::os::unix::fs::PermissionsExt;

    let temp = tempdir().unwrap();
    let qq_root = temp.path().join("qq");
    let ori = qq_root.join("account/nt_data/Emoji/personal_emoji/Ori");
    fs::create_dir_all(&ori).unwrap();
    make_png(&ori.join("source.png"), [51, 52, 53, 255]);
    let source_snapshot = unique_poc("retry-source", "json");
    poc()
        .args([
            "qq-scan",
            "--root",
            qq_root.to_str().unwrap(),
            "--output",
            source_snapshot.to_str().unwrap(),
        ])
        .assert()
        .success();
    let wechat = temp.path().join("wechat");
    fs::create_dir(&wechat).unwrap();
    let profile = repo().join("profiles/wechat/4.1.10-zh-Hans.json");
    let db = unique_poc("retry-job", "sqlite3");
    let arguments = [
        "run-batch",
        "--qq-root",
        qq_root.to_str().unwrap(),
        "--source-snapshot",
        source_snapshot.to_str().unwrap(),
        "--wechat-root",
        wechat.to_str().unwrap(),
        "--profile",
        profile.to_str().unwrap(),
        "--db",
        db.to_str().unwrap(),
        "--stop-after",
        "1",
    ];
    poc()
        .env_remove("STICKER_POC_AX_HELPER")
        .args(arguments)
        .assert()
        .failure()
        .stderr(predicate::str::contains("E_AX_PERMISSION"));
    assert!(!db.exists());
    let staged = fs::read_dir(job_assets_root(&db).join("staged"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect::<Vec<_>>();
    assert_eq!(staged.len(), 1);
    let staged_before = fs::read(&staged[0]).unwrap();

    let helper = temp.path().join("retry-helper.sh");
    fs::write(
        &helper,
        r#"#!/bin/sh
while IFS= read -r line; do
  case "$line" in
    *permission*) printf '%s\n' '{"ok":true,"trusted":true}' ;;
    *applicationInfo*) printf '%s\n' '{"ok":true,"processId":42,"version":"4.1.10"}' ;;
    *frontmost*) printf '%s\n' '{"ok":true,"frontmost":true}' ;;
    *countMatches*) printf '%s\n' '{"ok":true,"matchCount":1}' ;;
    *) printf '%s\n' '{"ok":false,"errorCode":"InvalidRequest"}' ;;
  esac
done
"#,
    )
    .unwrap();
    let mut permissions = fs::metadata(&helper).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&helper, permissions).unwrap();
    poc()
        .env("STICKER_POC_AX_HELPER", &helper)
        .args(arguments)
        .assert()
        .success()
        .stdout(predicate::str::contains("batch_stopped_after=1"));
    assert_eq!(
        fs::read_dir(job_assets_root(&db).join("staged"))
            .unwrap()
            .count(),
        1
    );
    assert_eq!(fs::read(&staged[0]).unwrap(), staged_before);
}

#[cfg(unix)]
#[test]
fn run_batch_deduplicates_equal_source_bytes_before_freezing_or_importing() {
    use std::os::unix::fs::PermissionsExt;

    let temp = tempdir().unwrap();
    let qq_root = temp.path().join("qq");
    let ori = qq_root.join("account/nt_data/Emoji/personal_emoji/Ori");
    fs::create_dir_all(&ori).unwrap();
    let first = ori.join("a-first.png");
    let duplicate = ori.join("b-strict-duplicate.png");
    make_png(&first, [77, 88, 99, 255]);
    fs::copy(&first, &duplicate).unwrap();
    assert_eq!(fs::read(&first).unwrap(), fs::read(&duplicate).unwrap());

    let source_snapshot = unique_poc("dedup-source", "json");
    poc()
        .args([
            "qq-scan",
            "--root",
            qq_root.to_str().unwrap(),
            "--output",
            source_snapshot.to_str().unwrap(),
        ])
        .assert()
        .success();

    let wechat = temp.path().join("wechat");
    fs::create_dir(&wechat).unwrap();
    let helper = temp.path().join("dedup-helper.sh");
    let log = temp.path().join("dedup-helper.jsonl");
    fs::write(
        &helper,
        r#"#!/bin/sh
count=0
while IFS= read -r line; do
  printf '%s\n' "$line" >> "$STICKER_TEST_AX_LOG"
  case "$line" in
    *permission*) printf '%s\n' '{"ok":true,"trusted":true}' ;;
    *applicationInfo*) printf '%s\n' '{"ok":true,"processId":42,"version":"4.1.10"}' ;;
    *frontmost*) printf '%s\n' '{"ok":true,"frontmost":true}' ;;
    *countMatches*)
      count=$((count + 1))
      if [ "$count" -eq 6 ]; then
        printf '%s\n' '{"ok":true,"matchCount":0}'
      else
        printf '%s\n' '{"ok":true,"matchCount":1}'
      fi
      ;;
    *"press"*|*"setValue"*|*"activate"*) printf '%s\n' '{"ok":true}' ;;
    *) printf '%s\n' '{"ok":false,"errorCode":"InvalidRequest"}' ;;
  esac
done
"#,
    )
    .unwrap();
    let mut permissions = fs::metadata(&helper).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&helper, permissions).unwrap();
    let db = unique_poc("dedup-job", "sqlite3");
    poc()
        .env("STICKER_POC_AX_HELPER", &helper)
        .env("STICKER_TEST_AX_LOG", &log)
        .args([
            "run-batch",
            "--qq-root",
            qq_root.to_str().unwrap(),
            "--source-snapshot",
            source_snapshot.to_str().unwrap(),
            "--wechat-root",
            wechat.to_str().unwrap(),
            "--profile",
            repo()
                .join("profiles/wechat/4.1.10-zh-Hans.json")
                .to_str()
                .unwrap(),
            "--db",
            db.to_str().unwrap(),
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("E_BATCH_FAILURES"));

    let items = JobStore::open_existing(&db).unwrap().all_items().unwrap();
    assert_eq!(
        items.len(),
        1,
        "job_meta expected_count must freeze one item"
    );
    let commands = fs::read_to_string(log).unwrap();
    assert_eq!(
        commands
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|command| command.get("setValue").is_some())
            .count(),
        1,
        "strict duplicate bytes must be imported only once"
    );
}

#[cfg(unix)]
#[test]
fn run_batch_preserves_first_seen_order_after_content_deduplication() {
    use std::os::unix::fs::PermissionsExt;

    let temp = tempdir().unwrap();
    let qq_root = temp.path().join("qq");
    let ori = qq_root.join("account/nt_data/Emoji/personal_emoji/Ori");
    fs::create_dir_all(&ori).unwrap();
    let first = ori.join("a-first.png");
    let duplicate = ori.join("b-duplicate.png");
    let second = ori.join("c-second.png");
    make_png(&first, [10, 20, 30, 255]);
    fs::copy(&first, &duplicate).unwrap();
    make_png(&second, [40, 50, 60, 255]);
    let expected = [&first, &second]
        .map(|path| {
            sticker_core::fingerprint_bytes(&fs::read(path).unwrap())
                .unwrap()
                .sha256
        })
        .to_vec();

    let source_snapshot = unique_poc("dedup-order-source", "json");
    poc()
        .args([
            "qq-scan",
            "--root",
            qq_root.to_str().unwrap(),
            "--output",
            source_snapshot.to_str().unwrap(),
        ])
        .assert()
        .success();
    let wechat = temp.path().join("wechat");
    fs::create_dir(&wechat).unwrap();
    let helper = temp.path().join("dedup-order-helper.sh");
    fs::write(
        &helper,
        r#"#!/bin/sh
while IFS= read -r line; do
  case "$line" in
    *permission*) printf '%s\n' '{"ok":true,"trusted":true}' ;;
    *applicationInfo*) printf '%s\n' '{"ok":true,"processId":42,"version":"4.1.10"}' ;;
    *frontmost*) printf '%s\n' '{"ok":true,"frontmost":true}' ;;
    *countMatches*) printf '%s\n' '{"ok":true,"matchCount":1}' ;;
    *) printf '%s\n' '{"ok":false,"errorCode":"InvalidRequest"}' ;;
  esac
done
"#,
    )
    .unwrap();
    let mut permissions = fs::metadata(&helper).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&helper, permissions).unwrap();
    let db = unique_poc("dedup-order-job", "sqlite3");
    poc()
        .env("STICKER_POC_AX_HELPER", &helper)
        .args([
            "run-batch",
            "--qq-root",
            qq_root.to_str().unwrap(),
            "--source-snapshot",
            source_snapshot.to_str().unwrap(),
            "--wechat-root",
            wechat.to_str().unwrap(),
            "--profile",
            repo()
                .join("profiles/wechat/4.1.10-zh-Hans.json")
                .to_str()
                .unwrap(),
            "--db",
            db.to_str().unwrap(),
            "--stop-after",
            "1",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("batch_stopped_after=1"));
    assert_eq!(
        JobStore::open_existing(&db)
            .unwrap()
            .all_items()
            .unwrap()
            .into_iter()
            .map(|item| item.source_sha256)
            .collect::<Vec<_>>(),
        expected
    );
}

#[cfg(unix)]
#[test]
fn cli_never_reports_complete_for_incomplete_or_unverified_batches() {
    use std::os::unix::fs::PermissionsExt;

    let temp = tempdir().unwrap();
    let qq_root = temp.path().join("qq");
    let ori = qq_root.join("account/nt_data/Emoji/personal_emoji/Ori");
    fs::create_dir_all(&ori).unwrap();
    make_png(&ori.join("source.png"), [61, 62, 63, 255]);
    let source_snapshot = unique_poc("exit-source", "json");
    poc()
        .args([
            "qq-scan",
            "--root",
            qq_root.to_str().unwrap(),
            "--output",
            source_snapshot.to_str().unwrap(),
        ])
        .assert()
        .success();
    let wechat = temp.path().join("wechat");
    fs::create_dir(&wechat).unwrap();
    let profile = repo().join("profiles/wechat/4.1.10-zh-Hans.json");

    for (mode, expected_code, expected_state) in [
        ("incomplete", "E_BATCH_INCOMPLETE", ItemState::Verifying),
        ("unverified", "E_BATCH_FAILURES", ItemState::Unverified),
    ] {
        let helper = temp.path().join(format!("{mode}-helper.sh"));
        let press_response = if mode == "incomplete" {
            r#"{"ok":false,"errorCode":"ActionFailed"}"#
        } else {
            r#"{"ok":true}"#
        };
        fs::write(
            &helper,
            format!(
                r#"#!/bin/sh
count=0
while IFS= read -r line; do
  case "$line" in
    *permission*) printf '%s\n' '{{"ok":true,"trusted":true}}' ;;
    *applicationInfo*) printf '%s\n' '{{"ok":true,"processId":42,"version":"4.1.10"}}' ;;
    *frontmost*) printf '%s\n' '{{"ok":true,"frontmost":true}}' ;;
    *countMatches*)
      count=$((count + 1))
      if [ "$count" -eq 6 ]; then
        printf '%s\n' '{{"ok":true,"matchCount":0}}'
      else
        printf '%s\n' '{{"ok":true,"matchCount":1}}'
      fi
      ;;
    *\"press\"*) printf '%s\n' '{}';;
    *\"setValue\"*|*\"activate\"*) printf '%s\n' '{{"ok":true}}' ;;
    *) printf '%s\n' '{{"ok":false,"errorCode":"InvalidRequest"}}' ;;
  esac
done
"#,
                press_response
            ),
        )
        .unwrap();
        let mut permissions = fs::metadata(&helper).unwrap().permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&helper, permissions).unwrap();
        let db = unique_poc(&format!("exit-{mode}"), "sqlite3");
        poc()
            .env("STICKER_POC_AX_HELPER", &helper)
            .args([
                "run-batch",
                "--qq-root",
                qq_root.to_str().unwrap(),
                "--source-snapshot",
                source_snapshot.to_str().unwrap(),
                "--wechat-root",
                wechat.to_str().unwrap(),
                "--profile",
                profile.to_str().unwrap(),
                "--db",
                db.to_str().unwrap(),
            ])
            .assert()
            .failure()
            .stdout(predicate::str::contains("batch_complete").not())
            .stderr(predicate::str::contains(expected_code));
        assert_eq!(
            JobStore::open_existing(&db).unwrap().all_items().unwrap()[0].state,
            expected_state
        );
    }
}

#[cfg(unix)]
#[test]
fn stop_and_resume_use_staged_copy_after_qq_source_is_deleted() {
    use std::os::unix::fs::PermissionsExt;

    let temp = tempdir().unwrap();
    let qq_root = temp.path().join("qq");
    let ori = qq_root.join("account/nt_data/Emoji/personal_emoji/Ori");
    fs::create_dir_all(&ori).unwrap();
    let original = ori.join("private-original-name.png");
    make_png(&original, [91, 32, 7, 255]);
    let original_bytes = fs::read(&original).unwrap();
    let source_snapshot = unique_poc("staging-source", "json");
    poc()
        .args([
            "qq-scan",
            "--root",
            qq_root.to_str().unwrap(),
            "--output",
            source_snapshot.to_str().unwrap(),
        ])
        .assert()
        .success();

    let wechat = temp.path().join("wechat");
    fs::create_dir(&wechat).unwrap();
    let helper = temp.path().join("read-only-helper.sh");
    fs::write(
        &helper,
        r#"#!/bin/sh
while IFS= read -r line; do
  case "$line" in
    *permission*) printf '%s\n' '{"ok":true,"trusted":true}' ;;
    *applicationInfo*) printf '%s\n' '{"ok":true,"processId":42,"version":"4.1.10"}' ;;
    *frontmost*) printf '%s\n' '{"ok":true,"frontmost":true}' ;;
    *countMatches*) printf '%s\n' '{"ok":true,"matchCount":1}' ;;
    *) printf '%s\n' '{"ok":false,"errorCode":"InvalidRequest"}' ;;
  esac
done
"#,
    )
    .unwrap();
    let mut permissions = fs::metadata(&helper).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&helper, permissions).unwrap();
    let db = unique_poc("staging-job", "sqlite3");
    let profile = repo().join("profiles/wechat/4.1.10-zh-Hans.json");
    poc()
        .env("STICKER_POC_AX_HELPER", &helper)
        .args([
            "run-batch",
            "--qq-root",
            qq_root.to_str().unwrap(),
            "--source-snapshot",
            source_snapshot.to_str().unwrap(),
            "--wechat-root",
            wechat.to_str().unwrap(),
            "--profile",
            profile.to_str().unwrap(),
            "--db",
            db.to_str().unwrap(),
            "--stop-after",
            "1",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("batch_stopped_after=1"))
        .stdout(predicate::str::contains("batch_complete").not());

    let store = JobStore::open_existing(&db).unwrap();
    let item = store.all_items().unwrap().pop().unwrap();
    let staged = PathBuf::from(&item.staged_path);
    assert_eq!(item.state, ItemState::Importing);
    assert_eq!(
        staged.parent().unwrap(),
        job_assets_root(&db).join("staged")
    );
    assert!(!item.staged_path.contains("private-original-name"));
    assert_eq!(fs::read(&staged).unwrap(), original_bytes);
    assert_eq!(
        fs::metadata(job_assets_root(&db))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    assert_eq!(
        fs::metadata(&staged).unwrap().permissions().mode() & 0o777,
        0o400
    );

    let second_db = unique_poc("staging-job-second", "sqlite3");
    poc()
        .env("STICKER_POC_AX_HELPER", &helper)
        .args([
            "run-batch",
            "--qq-root",
            qq_root.to_str().unwrap(),
            "--source-snapshot",
            source_snapshot.to_str().unwrap(),
            "--wechat-root",
            wechat.to_str().unwrap(),
            "--profile",
            profile.to_str().unwrap(),
            "--db",
            second_db.to_str().unwrap(),
            "--stop-after",
            "1",
        ])
        .assert()
        .success();
    let second_staged = PathBuf::from(
        &JobStore::open_existing(&second_db)
            .unwrap()
            .all_items()
            .unwrap()[0]
            .staged_path,
    );
    assert_ne!(staged.parent(), second_staged.parent());
    assert_eq!(
        second_staged.parent().unwrap(),
        job_assets_root(&second_db).join("staged")
    );

    fs::copy(&staged, wechat.join("imported.png")).unwrap();
    fs::remove_dir_all(&qq_root).unwrap();
    poc()
        .env("STICKER_POC_AX_HELPER", &helper)
        .args([
            "resume",
            "--qq-root",
            qq_root.to_str().unwrap(),
            "--wechat-root",
            wechat.to_str().unwrap(),
            "--profile",
            profile.to_str().unwrap(),
            "--db",
            db.to_str().unwrap(),
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("batch_complete"));
    assert_eq!(
        JobStore::open_existing(&db).unwrap().all_items().unwrap()[0].state,
        ItemState::Verified
    );
}

#[test]
fn resume_and_report_reject_missing_database_without_creating_it() {
    let temp = tempdir().unwrap();
    let root = temp.path().join("root");
    fs::create_dir_all(&root).unwrap();
    let profile = repo().join("profiles/wechat/4.1.10-zh-Hans.json");
    let missing = unique_poc("missing", "sqlite3");
    let missing_report = unique_poc("missing-report", "md");
    poc()
        .args([
            "resume",
            "--qq-root",
            root.to_str().unwrap(),
            "--wechat-root",
            root.to_str().unwrap(),
            "--profile",
            profile.to_str().unwrap(),
            "--db",
            missing.to_str().unwrap(),
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("E_JOB_DB_NOT_FOUND"));
    poc()
        .args([
            "report",
            "--db",
            missing.to_str().unwrap(),
            "--output",
            missing_report.to_str().unwrap(),
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("E_JOB_DB_NOT_FOUND"));
    assert!(!missing.exists());
}

#[test]
fn resume_rejects_database_source_paths_outside_the_staged_directory() {
    let temp = tempdir().unwrap();
    let qq_root = temp.path().join("qq");
    fs::create_dir_all(qq_root.join("account/nt_data/Emoji/personal_emoji/Ori")).unwrap();
    let wechat = temp.path().join("wechat");
    fs::create_dir(&wechat).unwrap();
    let outside = temp.path().join("outside.png");
    make_png(&outside, [6, 7, 8, 255]);
    let fingerprint = sticker_core::fingerprint_bytes(&fs::read(&outside).unwrap()).unwrap();
    let db = unique_poc("unsafe-source", "sqlite3");
    create_test_job_assets(&db);
    JobStore::initialize(
        &db,
        &[NewItem {
            source_sha256: fingerprint.sha256,
            staged_path: outside.to_string_lossy().into_owned(),
        }],
    )
    .unwrap();
    poc()
        .env_remove("STICKER_POC_AX_HELPER")
        .args([
            "resume",
            "--qq-root",
            qq_root.to_str().unwrap(),
            "--wechat-root",
            wechat.to_str().unwrap(),
            "--profile",
            repo()
                .join("profiles/wechat/4.1.10-zh-Hans.json")
                .to_str()
                .unwrap(),
            "--db",
            db.to_str().unwrap(),
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("E_SOURCE_CHANGED"));
}

#[test]
fn stop_after_zero_is_rejected_before_live_gates() {
    let dummy = unique_poc("dummy", "json");
    let zero_db = unique_poc("zero", "sqlite3");
    poc()
        .args([
            "run-batch",
            "--qq-root",
            "/missing",
            "--source-snapshot",
            dummy.to_str().unwrap(),
            "--wechat-root",
            "/missing",
            "--profile",
            "/missing",
            "--db",
            zero_db.to_str().unwrap(),
            "--stop-after",
            "0",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("E_INVALID_ARGS"));
}

#[test]
fn run_batch_rejects_empty_or_nonempty_existing_database_without_mutation() {
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    for populated in [false, true] {
        let case_dir = unique_poc(&format!("existing-{populated}"), "dir");
        fs::create_dir_all(&case_dir).unwrap();
        let db = case_dir.join("job.sqlite3");
        if db.exists() {
            fs::remove_file(&db).unwrap();
        }
        if populated {
            JobStore::initialize(
                &db,
                &[NewItem {
                    source_sha256: "existing-sha".into(),
                    staged_path: "/existing/staged.png".into(),
                }],
            )
            .unwrap();
        } else {
            fs::write(&db, []).unwrap();
        }
        let before = populated.then(|| JobStore::open_existing(&db).unwrap().all_items().unwrap());
        let bytes_before = fs::read(&db).unwrap();
        let staged_dir = job_assets_root(&db).join("staged");
        let staged_count_before = fs::read_dir(&staged_dir)
            .map(|entries| entries.count())
            .unwrap_or_default();
        let helper_dir = tempdir().unwrap();
        let helper = helper_dir.path().join("helper.sh");
        let marker = db
            .parent()
            .unwrap()
            .join(format!("helper-marker-{populated}"));
        #[cfg(unix)]
        {
            fs::write(
                &helper,
                format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
            )
            .unwrap();
            let mut permissions = fs::metadata(&helper).unwrap().permissions();
            permissions.set_mode(0o755);
            fs::set_permissions(&helper, permissions).unwrap();
        }
        poc()
            .env("STICKER_POC_AX_HELPER", &helper)
            .args([
                "run-batch",
                "--qq-root",
                "/missing",
                "--source-snapshot",
                "/missing",
                "--wechat-root",
                "/missing",
                "--profile",
                "/missing",
                "--db",
                db.to_str().unwrap(),
            ])
            .assert()
            .failure()
            .stderr(predicate::str::contains("E_JOB_DB_EXISTS"))
            .stderr(predicate::str::contains("E_AX_PERMISSION").not())
            .stderr(predicate::str::contains(db.to_string_lossy().as_ref()).not())
            .stderr(predicate::str::is_match("[0-9a-f]{64}").unwrap().not());
        if let Some(before) = before {
            assert_eq!(
                JobStore::open_existing(&db).unwrap().all_items().unwrap(),
                before
            );
        }
        assert_eq!(fs::read(&db).unwrap(), bytes_before);
        assert_eq!(
            fs::read_dir(&staged_dir)
                .map(|entries| entries.count())
                .unwrap_or_default(),
            staged_count_before
        );
        assert!(
            !marker.exists(),
            "existing DB gate must precede helper launch"
        );
    }
}

#[test]
fn active_job_lock_blocks_run_and_resume_before_helper_or_database_work() {
    let db = unique_poc("locked", "sqlite3");
    let lock = db.with_extension("sqlite3.lock");
    if lock.exists() {
        fs::remove_file(&lock).unwrap();
    }
    let lock_file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&lock)
        .unwrap();
    fs2::FileExt::try_lock_exclusive(&lock_file).unwrap();
    let marker = unique_poc("locked-helper-marker", "txt");
    for command in ["run-batch", "resume"] {
        let mut args = vec![command, "--qq-root", "/missing"];
        if command == "run-batch" {
            args.extend(["--source-snapshot", "/missing"]);
        }
        args.extend([
            "--wechat-root",
            "/missing",
            "--profile",
            "/missing",
            "--db",
            db.to_str().unwrap(),
        ]);
        poc()
            .env("STICKER_POC_AX_HELPER", marker.to_str().unwrap())
            .args(args)
            .assert()
            .failure()
            .stderr(predicate::str::contains("E_JOB_LOCKED"));
    }
    assert!(!db.exists());
    assert!(!marker.exists());
}

#[cfg(unix)]
#[test]
fn concurrent_run_batch_processes_allow_only_one_helper_and_initialization() {
    use std::os::unix::fs::PermissionsExt;

    let temp = tempdir().unwrap();
    let qq_root = temp.path().join("qq");
    let ori = qq_root.join("account/nt_data/Emoji/personal_emoji/Ori");
    fs::create_dir_all(&ori).unwrap();
    make_png(&ori.join("source.png"), [12, 34, 56, 255]);
    let snapshot = unique_poc("concurrent-source", "json");
    poc()
        .args([
            "qq-scan",
            "--root",
            qq_root.to_str().unwrap(),
            "--output",
            snapshot.to_str().unwrap(),
        ])
        .assert()
        .success();
    let wechat = temp.path().join("wechat");
    fs::create_dir(&wechat).unwrap();
    let helper = temp.path().join("blocking-helper.sh");
    let marker = temp.path().join("helper-started");
    let hold = temp.path().join("hold-helper");
    fs::write(&hold, b"hold").unwrap();
    fs::write(
        &helper,
        format!(
            r#"#!/bin/sh
while IFS= read -r line; do
  case "$line" in
    *permission*)
      touch '{}'
      while [ -e '{}' ]; do sleep 0.02; done
      printf '%s\n' '{{"ok":true,"trusted":true}}'
      ;;
    *applicationInfo*) printf '%s\n' '{{"ok":true,"processId":42,"version":"4.1.10"}}' ;;
    *frontmost*) printf '%s\n' '{{"ok":true,"frontmost":true}}' ;;
    *countMatches*) printf '%s\n' '{{"ok":true,"matchCount":1}}' ;;
    *) printf '%s\n' '{{"ok":false,"errorCode":"InvalidRequest"}}' ;;
  esac
done
"#,
            marker.display(),
            hold.display()
        ),
    )
    .unwrap();
    let mut permissions = fs::metadata(&helper).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&helper, permissions).unwrap();

    let db = unique_poc("concurrent-job", "sqlite3");
    let profile = repo().join("profiles/wechat/4.1.10-zh-Hans.json");
    let arguments = [
        "run-batch",
        "--qq-root",
        qq_root.to_str().unwrap(),
        "--source-snapshot",
        snapshot.to_str().unwrap(),
        "--wechat-root",
        wechat.to_str().unwrap(),
        "--profile",
        profile.to_str().unwrap(),
        "--db",
        db.to_str().unwrap(),
        "--stop-after",
        "1",
    ];
    let first = ProcessCommand::new(env!("CARGO_BIN_EXE_sticker-poc"))
        .env("STICKER_POC_AX_HELPER", &helper)
        .args(arguments)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    for _ in 0..100 {
        if marker.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        marker.exists(),
        "first helper did not reach the controlled gate"
    );
    assert!(
        !db.exists(),
        "initialization must wait until live gates finish"
    );

    poc()
        .env("STICKER_POC_AX_HELPER", &helper)
        .args(arguments)
        .assert()
        .failure()
        .stderr(predicate::str::contains("E_JOB_LOCKED"));

    fs::remove_file(&hold).unwrap();
    let output = first.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "first process failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("batch_stopped_after=1"));
    assert_eq!(
        JobStore::open_existing(&db)
            .unwrap()
            .all_items()
            .unwrap()
            .len(),
        1
    );
}

#[cfg(unix)]
#[test]
fn generator_rejects_symlink_output_without_touching_target() {
    use std::os::unix::fs::symlink;
    let external = tempdir().unwrap();
    let marker = external.path().join("marker");
    fs::write(&marker, "untouched").unwrap();
    let link = unique_poc("fixture-symlink", "dir");
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    if fs::symlink_metadata(&link).is_ok() {
        fs::remove_file(&link).unwrap();
    }
    symlink(external.path(), &link).unwrap();
    poc()
        .args([
            "generate-fixtures",
            "--output",
            link.to_str().unwrap(),
            "--valid-count",
            "30",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("E_OUTPUT_PATH"));
    assert_eq!(fs::read_to_string(marker).unwrap(), "untouched");
    assert_eq!(fs::read_dir(external.path()).unwrap().count(), 1);
}

#[test]
fn unsupported_profile_has_fixed_error_code() {
    let temp = tempdir().unwrap();
    let profile = temp.path().join("unknown.json");
    fs::write(
        &profile,
        fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../profiles/wechat/4.1.10-zh-Hans.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let text = fs::read_to_string(&profile)
        .unwrap()
        .replace("4.1.10", "9.9.9");
    fs::write(&profile, text).unwrap();
    poc()
        .args(["profile-check", "--profile", profile.to_str().unwrap()])
        .assert()
        .failure()
        .stderr(predicate::str::contains("E_PROFILE_UNSUPPORTED"))
        .stderr(predicate::str::contains(profile.to_string_lossy().as_ref()).not());
}

#[test]
fn missing_accessibility_helper_fails_closed() {
    let profile =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../profiles/wechat/4.1.10-zh-Hans.json");
    poc()
        .env("STICKER_POC_AX_HELPER", "/definitely/not/a/helper")
        .args(["profile-check", "--profile", profile.to_str().unwrap()])
        .assert()
        .failure()
        .stderr(predicate::str::contains("E_AX_PERMISSION"))
        .stderr(predicate::str::contains("/definitely").not());
}

#[cfg(unix)]
#[test]
fn profile_check_supports_four_read_only_selector_stages() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempdir().unwrap();
    let helper = temp.path().join("helper.sh");
    let log = temp.path().join("commands.jsonl");
    fs::write(
        &helper,
        r#"#!/bin/sh
while IFS= read -r line; do
  printf '%s\n' "$line" >> "$STICKER_TEST_AX_LOG"
  case "$line" in
    *permission*) printf '%s\n' '{"ok":true,"trusted":true}' ;;
    *applicationInfo*) printf '%s\n' '{"ok":true,"processId":42,"version":"4.1.10"}' ;;
    *frontmost*) printf '%s\n' '{"ok":true,"frontmost":true}' ;;
    *countMatches*) printf '%s\n' '{"ok":true,"matchCount":1}' ;;
    *) printf '%s\n' '{"ok":false,"errorCode":"InvalidRequest"}' ;;
  esac
done
"#,
    )
    .unwrap();
    let mut permissions = fs::metadata(&helper).unwrap().permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&helper, permissions).unwrap();
    let profile = repo().join("profiles/wechat/4.1.10-zh-Hans.json");
    for stage in ["ready", "file", "confirm", "completion"] {
        poc()
            .env("STICKER_POC_AX_HELPER", &helper)
            .env("STICKER_TEST_AX_LOG", &log)
            .args([
                "profile-check",
                "--profile",
                profile.to_str().unwrap(),
                "--stage",
                stage,
            ])
            .assert()
            .success()
            .stdout(predicate::str::contains(
                "profile_identity_stage_selectors_compatible",
            ));
    }
    let commands = fs::read_to_string(log)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .collect::<Vec<_>>();
    assert!(
        commands.iter().all(|command| {
            command.get("press").is_none()
                && command.get("setValue").is_none()
                && command.get("activate").is_none()
        }),
        "profile-check must remain read-only"
    );
    let profile_json: Value = serde_json::from_slice(&fs::read(profile).unwrap()).unwrap();
    let bundle_id = profile_json["bundle_id"].clone();
    let version = profile_json["version"].clone();
    let stage_selectors = [
        vec![
            profile_json["ready_marker"].clone(),
            profile_json["add_button"].clone(),
        ],
        vec![
            profile_json["file_field"].clone(),
            profile_json["open_button"].clone(),
        ],
        vec![profile_json["confirm_button"].clone()],
        vec![profile_json["completion_marker"].clone()],
    ];
    let mut expected_commands = Vec::new();
    for selectors in stage_selectors {
        expected_commands.push(json!({"permission": {"prompt": false}}));
        expected_commands.push(json!({
            "applicationInfo": {"bundleId": bundle_id.clone()}
        }));
        expected_commands.push(json!({
            "frontmost": {"bundleId": bundle_id.clone()}
        }));
        for selector in selectors {
            expected_commands.push(json!({
                "countMatches": {
                    "bundleId": bundle_id.clone(),
                    "processId": 42,
                    "version": version.clone(),
                    "selector": selector,
                    "maxDepth": 12
                }
            }));
        }
    }
    assert_eq!(commands, expected_commands);
}

#[test]
fn unknown_command_is_nonzero_without_path_or_hash_leak() {
    poc()
        .arg("unknown")
        .assert()
        .failure()
        .stderr(predicate::str::contains("/Users/").not())
        .stderr(predicate::str::is_match("[0-9a-f]{64}").unwrap().not());
}
