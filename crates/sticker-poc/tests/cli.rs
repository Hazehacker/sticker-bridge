use assert_cmd::Command;
use predicates::prelude::*;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
use sticker_core::ItemState;
use sticker_job::JobStore;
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
    let output = poc_output(&format!("cli-fixtures-{}", std::process::id()));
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

#[test]
fn fixture_generation_is_deterministic_across_fresh_directories() {
    let first = poc_output(&format!("deterministic-a-{}", std::process::id()));
    let second = poc_output(&format!("deterministic-b-{}", std::process::id()));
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

#[test]
fn qq_and_wechat_scans_are_read_only_and_redacted() {
    let temp = tempdir().unwrap();
    let qq_root = temp.path().join("qq");
    let ori = qq_root.join("account/nt_data/Emoji/personal_emoji/Ori");
    fs::create_dir_all(&ori).unwrap();
    make_png(&ori.join("source.png"), [10, 20, 30, 255]);
    let qq_output = poc_output("qq-cli-snapshot.json");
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
    let wechat_output = poc_output("wechat-cli-snapshot.json");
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
    let db = poc_output("report-job.sqlite3");
    if db.exists() {
        fs::remove_file(&db).unwrap();
    }
    let store = JobStore::open(&db).unwrap();
    store
        .create_item(
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "/private/account/secret-file.png",
            ItemState::Queued,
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

    let sanitized = repo().join("target/sanitized-cli-report.md");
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

#[test]
fn run_and_resume_fail_closed_before_real_automation() {
    let temp = tempdir().unwrap();
    let qq_root = temp.path().join("qq");
    let ori = qq_root.join("account/nt_data/Emoji/personal_emoji/Ori");
    fs::create_dir_all(&ori).unwrap();
    make_png(&ori.join("source.png"), [1, 2, 3, 255]);
    let source_snapshot = poc_output("batch-source.json");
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
    let db = poc_output("batch-no-helper.sqlite3");
    if db.exists() {
        fs::remove_file(&db).unwrap();
    }
    for command in ["run-batch", "resume"] {
        if command == "resume" {
            JobStore::open(&db).unwrap();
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
fn stop_and_resume_use_staged_copy_after_qq_source_is_deleted() {
    use std::os::unix::fs::PermissionsExt;

    let temp = tempdir().unwrap();
    let qq_root = temp.path().join("qq");
    let ori = qq_root.join("account/nt_data/Emoji/personal_emoji/Ori");
    fs::create_dir_all(&ori).unwrap();
    let original = ori.join("private-original-name.png");
    make_png(&original, [91, 32, 7, 255]);
    let original_bytes = fs::read(&original).unwrap();
    let source_snapshot = poc_output(&format!("staging-source-{}.json", std::process::id()));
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
    let db = poc_output(&format!("staging-job-{}.sqlite3", std::process::id()));
    if db.exists() {
        fs::remove_file(&db).unwrap();
    }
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
        db.parent().unwrap().join("staged")
    );
    assert!(!item.staged_path.contains("private-original-name"));
    assert_eq!(fs::read(&staged).unwrap(), original_bytes);

    fs::copy(&staged, wechat.join("imported.png")).unwrap();
    fs::remove_file(&original).unwrap();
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
    let missing = poc_output(&format!("missing-{}.sqlite3", std::process::id()));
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
            poc_output("missing-report.md").to_str().unwrap(),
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
    let db = poc_output(&format!("unsafe-source-{}.sqlite3", std::process::id()));
    JobStore::open(&db)
        .unwrap()
        .create_item(
            &fingerprint.sha256,
            outside.to_str().unwrap(),
            ItemState::Queued,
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
    let dummy = poc_output("dummy.json");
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
            poc_output("zero.sqlite3").to_str().unwrap(),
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
        let db = poc_output(&format!(
            "existing-{}-{}.sqlite3",
            populated,
            std::process::id()
        ));
        if db.exists() {
            fs::remove_file(&db).unwrap();
        }
        let store = JobStore::open(&db).unwrap();
        if populated {
            store
                .create_item("existing-sha", "/existing/staged.png", ItemState::Queued)
                .unwrap();
        }
        let before = store.all_items().unwrap();
        drop(store);
        let bytes_before = fs::read(&db).unwrap();
        let staged_dir = db.parent().unwrap().join("staged");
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
        assert_eq!(
            JobStore::open_existing(&db).unwrap().all_items().unwrap(),
            before
        );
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

#[cfg(unix)]
#[test]
fn generator_rejects_symlink_output_without_touching_target() {
    use std::os::unix::fs::symlink;
    let external = tempdir().unwrap();
    let marker = external.path().join("marker");
    fs::write(&marker, "untouched").unwrap();
    let link = poc_output("fixture-symlink");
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
    let profile = repo().join("profiles/wechat/4.1.10-zh-Hans.json");
    for stage in ["ready", "file", "confirm", "completion"] {
        poc()
            .env("STICKER_POC_AX_HELPER", &helper)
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
