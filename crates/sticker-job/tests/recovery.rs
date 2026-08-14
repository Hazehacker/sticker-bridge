use std::{
    path::Path,
    sync::{Arc, Barrier},
};

use macos_ax_client::ImportError;
use sticker_core::{ItemState, MediaFingerprint};
use sticker_job::{BatchAutomation, BatchExit, JobRunner, JobStore, RunnerError};
use sticker_scan::ScannedAsset;
use tempfile::tempdir;

fn plans(count: usize, root: &Path) -> Vec<sticker_job::NewItem> {
    (0..count)
        .map(|index| sticker_job::NewItem {
            source_sha256: format!("sha-{index}"),
            staged_path: root
                .join(format!("{index}.png"))
                .to_string_lossy()
                .into_owned(),
        })
        .collect()
}

fn initialize_items(root: &Path, mut items: Vec<sticker_job::NewItem>) -> JobStore {
    for item in &mut items {
        let path = Path::new(&item.staged_path);
        if let (Some(parent), Some(name)) = (path.parent(), path.file_name())
            && let Ok(parent) = parent.canonicalize()
        {
            item.staged_path = parent.join(name).to_string_lossy().into_owned();
        }
    }
    JobStore::initialize(&root.join("job.sqlite3"), &items).unwrap()
}

#[test]
fn initialization_freezes_all_items_and_validates_metadata() {
    let temp = tempdir().unwrap();
    let db = temp.path().join("job.sqlite3");
    JobStore::initialize(&db, &plans(3, temp.path())).unwrap();
    let reopened = JobStore::open_existing(&db).unwrap();
    assert_eq!(reopened.all_items().unwrap().len(), 3);
}

#[cfg(unix)]
#[test]
fn initialized_database_is_private_regular_and_single_linked() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    let temp = tempdir().unwrap();
    let db = temp.path().join("private.sqlite3");
    JobStore::initialize(&db, &plans(1, temp.path())).unwrap();
    let metadata = std::fs::symlink_metadata(&db).unwrap();
    assert!(metadata.is_file());
    assert!(!metadata.file_type().is_symlink());
    assert_eq!(metadata.nlink(), 1);
    assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
}

#[cfg(unix)]
#[test]
fn existing_database_open_rejects_public_mode_and_hardlinks() {
    use std::os::unix::fs::PermissionsExt;

    let temp = tempdir().unwrap();
    let db = temp.path().join("unsafe-open.sqlite3");
    let store = JobStore::initialize(&db, &plans(1, temp.path())).unwrap();
    drop(store);

    std::fs::set_permissions(&db, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(JobStore::open_existing(&db).is_err());
    assert!(JobStore::open_read_only(&db).is_err());

    std::fs::set_permissions(&db, std::fs::Permissions::from_mode(0o600)).unwrap();
    let alias = temp.path().join("alias.sqlite3");
    std::fs::hard_link(&db, &alias).unwrap();
    assert!(JobStore::open_existing(&db).is_err());
    assert!(JobStore::open_read_only(&alias).is_err());
}

#[test]
fn open_existing_rejects_empty_partial_or_count_mismatch_database() {
    let temp = tempdir().unwrap();
    let empty = temp.path().join("empty.sqlite3");
    std::fs::write(&empty, []).unwrap();
    assert!(JobStore::open_existing(&empty).is_err());

    let partial = temp.path().join("partial.sqlite3");
    rusqlite::Connection::open(&partial)
        .unwrap()
        .execute_batch("CREATE TABLE migration_item (id TEXT PRIMARY KEY);")
        .unwrap();
    assert!(JobStore::open_existing(&partial).is_err());

    let mismatch = temp.path().join("mismatch.sqlite3");
    JobStore::initialize(&mismatch, &plans(2, temp.path())).unwrap();
    rusqlite::Connection::open(&mismatch)
        .unwrap()
        .execute("UPDATE job_meta SET expected_count = 99", [])
        .unwrap();
    assert!(JobStore::open_existing(&mismatch).is_err());
}

#[cfg(unix)]
#[test]
fn open_existing_requires_the_exact_v2_schema_contract() {
    use std::os::unix::fs::PermissionsExt;

    let temp = tempdir().unwrap();
    let weak = temp.path().join("weak-schema.sqlite3");
    let connection = rusqlite::Connection::open(&weak).unwrap();
    connection
        .execute_batch(
            "CREATE TABLE migration_item (
               id TEXT PRIMARY KEY, source_sha256 TEXT NOT NULL, staged_path TEXT NOT NULL,
               state TEXT NOT NULL, import_attempts INTEGER NOT NULL,
               before_snapshot_path TEXT, before_snapshot_json BLOB,
               before_snapshot_sha256 TEXT, before_snapshot_len INTEGER,
               verify_outcome TEXT, updated_at_unix_ms INTEGER NOT NULL
             );
             CREATE TABLE job_meta (
               id INTEGER PRIMARY KEY, schema_version INTEGER NOT NULL,
               initialized INTEGER NOT NULL, expected_count INTEGER NOT NULL
             );
             INSERT INTO migration_item
               (id, source_sha256, staged_path, state, import_attempts, updated_at_unix_ms)
             VALUES ('00000000-0000-0000-0000-000000000001', 'source', '/staged.png',
                     'Queued', 0, 1);
             INSERT INTO job_meta VALUES (1, 2, 1, 1);",
        )
        .unwrap();
    drop(connection);
    std::fs::set_permissions(&weak, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert!(JobStore::open_existing(&weak).is_err());
    assert!(JobStore::open_read_only(&weak).is_err());

    for mutation in ["drop-index", "extra-trigger", "extra-view"] {
        let db = temp.path().join(format!("{mutation}.sqlite3"));
        drop(JobStore::initialize(&db, &plans(1, temp.path())).unwrap());
        let connection = rusqlite::Connection::open(&db).unwrap();
        match mutation {
            "drop-index" => connection
                .execute_batch("DROP INDEX migration_item_idempotency;")
                .unwrap(),
            "extra-trigger" => connection
                .execute_batch(
                    "CREATE TRIGGER unexpected_trigger AFTER INSERT ON migration_item
                     BEGIN SELECT 1; END;",
                )
                .unwrap(),
            "extra-view" => connection
                .execute_batch("CREATE VIEW unexpected_view AS SELECT id FROM migration_item;")
                .unwrap(),
            _ => unreachable!(),
        }
        drop(connection);
        assert!(JobStore::open_existing(&db).is_err(), "{mutation}");
        assert!(JobStore::open_read_only(&db).is_err(), "{mutation}");
    }
}

#[test]
fn opening_rejects_state_evidence_mismatch_even_if_sql_checks_were_bypassed() {
    let temp = tempdir().unwrap();
    let db = temp.path().join("invalid-evidence.sqlite3");
    JobStore::initialize(&db, &plans(1, temp.path())).unwrap();
    let connection = rusqlite::Connection::open(&db).unwrap();
    connection
        .execute_batch(
            "PRAGMA ignore_check_constraints = ON;
             UPDATE migration_item
             SET state = 'Verified', import_attempts = 1,
                 before_snapshot_path = '/before.json', verify_outcome = NULL;",
        )
        .unwrap();
    assert!(matches!(
        JobStore::open_existing(&db),
        Err(sticker_job::JobError::InvalidData)
    ));
}

#[test]
fn initialization_failure_does_not_publish_a_resumable_database() {
    let temp = tempdir().unwrap();
    let db = temp.path().join("failed.sqlite3");
    let duplicate = sticker_job::NewItem {
        source_sha256: "same".into(),
        staged_path: "/same.png".into(),
    };
    assert!(JobStore::initialize(&db, &[duplicate.clone(), duplicate]).is_err());
    assert!(!db.exists());
}

#[test]
fn interrupted_import_resumes_at_verification() {
    let temp = tempdir().unwrap();
    let store = initialize_items(
        temp.path(),
        vec![sticker_job::NewItem {
            source_sha256: "source-sha".into(),
            staged_path: "/private/tmp/staged.png".into(),
        }],
    );
    let item = store.all_items().unwrap()[0].id;
    store
        .mark_import_started(item, "/private/tmp/before.json", br#"[{"relative_path":"a.png","fingerprint":{"sha256":"abc","bytes":1,"format":"png","width":1,"height":1,"animated":false}}]"#)
        .unwrap();
    let recovered = store.recover_item(item).unwrap();
    assert_eq!(recovered.state, ItemState::Verifying);
    assert_eq!(recovered.import_attempts, 1);
    assert_eq!(
        recovered.before_snapshot_path.as_deref(),
        Some("/private/tmp/before.json")
    );
    assert_eq!(
        recovered.before_snapshot_json.as_deref(),
        Some(br#"[{"relative_path":"a.png","fingerprint":{"sha256":"abc","bytes":1,"format":"png","width":1,"height":1,"animated":false}}]"#.as_slice())
    );
    assert_eq!(
        recovered.before_snapshot_len,
        recovered.before_snapshot_json.as_ref().map(Vec::len)
    );
    assert_eq!(
        recovered.before_snapshot_sha256.as_deref().map(str::len),
        Some(64)
    );
}

#[test]
fn import_start_is_optimistic() {
    let temp = tempdir().unwrap();
    let store = initialize_items(
        temp.path(),
        vec![sticker_job::NewItem {
            source_sha256: "source-sha".into(),
            staged_path: "/private/tmp/staged.png".into(),
        }],
    );
    let first = store.all_items().unwrap()[0].id;
    store
        .mark_import_started(first, "/before.json", b"[]")
        .unwrap();
    assert!(matches!(
        store.mark_import_started(first, "/before.json", b"[]"),
        Err(sticker_job::JobError::ConcurrentStateChange)
    ));
}

#[test]
fn recovery_rejects_a_valid_json_snapshot_replaced_after_import_started() {
    let temp = tempdir().unwrap();
    let staged = temp.path().join("replaced-evidence.png");
    let fingerprint = tiny_png(&staged);
    let store = initialize_items(
        temp.path(),
        vec![sticker_job::NewItem {
            source_sha256: fingerprint.sha256,
            staged_path: staged.to_string_lossy().into_owned(),
        }],
    );
    let snapshots = temp.path().join("snapshots");
    let mut automation = FakeAutomation::default();
    assert_eq!(
        JobRunner::new(&store, snapshots.clone(), &mut automation)
            .run(Some(1))
            .unwrap(),
        BatchExit::StoppedAfter(1)
    );
    let item = store.all_items().unwrap().remove(0);
    std::fs::write(
        snapshots.join(format!("{}-before.json", item.id)),
        br#"[{"relative_path":"other.png","fingerprint":{"sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","bytes":1,"format":"png","width":1,"height":1,"animated":false}}]"#,
    )
    .unwrap();
    assert!(matches!(
        JobRunner::new(&store, snapshots, &mut automation).resume(),
        Err(RunnerError::InvalidSource)
    ));
    assert_eq!(store.get_item(item.id).unwrap().state, ItemState::Verifying);
}

#[test]
fn concurrent_initializers_never_replace_the_winner() {
    let temp = tempdir().unwrap();
    let db = temp.path().join("job.sqlite3");
    let barrier = Arc::new(Barrier::new(2));
    let handles: Vec<_> = (0..2)
        .map(|index| {
            let db = db.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                JobStore::initialize(
                    &db,
                    &[sticker_job::NewItem {
                        source_sha256: format!("winner-{index}"),
                        staged_path: format!("/{index}.png"),
                    }],
                )
                .is_ok()
            })
        })
        .collect();
    let winners = handles
        .into_iter()
        .map(|handle| handle.join().unwrap())
        .filter(|won| *won)
        .count();
    assert_eq!(winners, 1);
    assert_eq!(
        JobStore::open_existing(&db)
            .unwrap()
            .all_items()
            .unwrap()
            .len(),
        1
    );
}

#[derive(Default)]
struct FakeAutomation {
    snapshots: Vec<Vec<ScannedAsset>>,
    scripted_snapshots: Vec<Result<Vec<ScannedAsset>, ImportError>>,
    scripted_imports: Vec<Result<(), ImportError>>,
    imports: usize,
    mismatch_imports: usize,
    mismatch_snapshots: usize,
    import_mutation: Option<ImportMutation>,
}

enum ImportMutation {
    Replace(Vec<u8>),
    ReplaceWithSameBytes,
    MakeWritable,
    #[cfg(unix)]
    SwapParent,
}

impl BatchAutomation for FakeAutomation {
    fn snapshot_target(&mut self) -> Result<Vec<ScannedAsset>, ImportError> {
        if !self.scripted_snapshots.is_empty() {
            return self.scripted_snapshots.remove(0);
        }
        if self.mismatch_snapshots > 0 {
            self.mismatch_snapshots -= 1;
            return Err(ImportError::UiMismatch);
        }
        if self.snapshots.is_empty() {
            Ok(Vec::new())
        } else {
            Ok(self.snapshots.remove(0))
        }
    }

    fn import(&mut self, staged_path: &Path) -> Result<(), ImportError> {
        self.imports += 1;
        match self.import_mutation.take() {
            Some(ImportMutation::Replace(bytes)) => {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::set_permissions(staged_path, std::fs::Permissions::from_mode(0o600))
                        .unwrap();
                }
                std::fs::write(staged_path, bytes).unwrap();
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::set_permissions(staged_path, std::fs::Permissions::from_mode(0o400))
                        .unwrap();
                }
            }
            Some(ImportMutation::ReplaceWithSameBytes) => {
                let bytes = std::fs::read(staged_path).unwrap();
                let backup = staged_path.with_extension("original-inode");
                std::fs::rename(staged_path, backup).unwrap();
                std::fs::write(staged_path, bytes).unwrap();
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::set_permissions(staged_path, std::fs::Permissions::from_mode(0o400))
                        .unwrap();
                }
            }
            Some(ImportMutation::MakeWritable) => {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::set_permissions(staged_path, std::fs::Permissions::from_mode(0o600))
                        .unwrap();
                }
            }
            #[cfg(unix)]
            Some(ImportMutation::SwapParent) => {
                use std::os::unix::fs::symlink;
                let parent = staged_path.parent().unwrap();
                let backup = parent.with_extension("swapped");
                std::fs::rename(parent, &backup).unwrap();
                symlink(&backup, parent).unwrap();
            }
            None => {}
        }
        if !self.scripted_imports.is_empty() {
            return self.scripted_imports.remove(0);
        }
        if self.mismatch_imports > 0 {
            self.mismatch_imports -= 1;
            Err(ImportError::UiMismatch)
        } else {
            Ok(())
        }
    }
}

#[cfg(unix)]
#[test]
fn staged_symlinks_and_hardlinks_are_rejected_before_import() {
    use std::os::unix::fs::symlink;

    for link_kind in ["symlink", "hardlink"] {
        let temp = tempdir().unwrap();
        let target = temp.path().join(format!("{link_kind}-target.png"));
        let fingerprint = tiny_png(&target);
        let staged = temp.path().join(format!("{link_kind}-staged.png"));
        if link_kind == "symlink" {
            symlink(&target, &staged).unwrap();
        } else {
            std::fs::hard_link(&target, &staged).unwrap();
        }
        let store = initialize_items(
            temp.path(),
            vec![sticker_job::NewItem {
                source_sha256: fingerprint.sha256,
                staged_path: staged.to_string_lossy().into_owned(),
            }],
        );
        let mut automation = FakeAutomation::default();
        assert!(matches!(
            JobRunner::new(&store, temp.path().join("snapshots"), &mut automation).run(None),
            Err(RunnerError::InvalidSource)
        ));
        assert_eq!(automation.imports, 0);
    }
}

#[cfg(unix)]
#[test]
fn staged_replacement_or_parent_swap_during_import_fails_closed() {
    for (label, mutation) in [
        (
            "replacement",
            ImportMutation::Replace(b"changed during import".to_vec()),
        ),
        ("same-bytes-new-inode", ImportMutation::ReplaceWithSameBytes),
        ("writable", ImportMutation::MakeWritable),
        ("parent-swap", ImportMutation::SwapParent),
    ] {
        let temp = tempdir().unwrap();
        let staged_dir = temp.path().join("owned-staged");
        std::fs::create_dir(&staged_dir).unwrap();
        let staged = staged_dir.join("staged.png");
        let fingerprint = tiny_png(&staged);
        let store = initialize_items(
            temp.path(),
            vec![sticker_job::NewItem {
                source_sha256: fingerprint.sha256,
                staged_path: staged.to_string_lossy().into_owned(),
            }],
        );
        let mut automation = FakeAutomation {
            import_mutation: Some(mutation),
            ..FakeAutomation::default()
        };
        assert!(matches!(
            JobRunner::new(&store, temp.path().join("snapshots"), &mut automation).run(None),
            Err(RunnerError::InvalidSource)
        ));
        assert_eq!(automation.imports, 1, "{label}");
        assert_eq!(store.all_items().unwrap()[0].state, ItemState::Importing);
    }
}

#[test]
fn after_snapshot_mismatches_leave_items_verifying_before_pause() {
    let temp = tempdir().unwrap();
    let mut items = Vec::new();
    for index in 0..4 {
        let path = temp.path().join(format!("after-{index}.png"));
        let fingerprint = tiny_png(&path);
        items.push(sticker_job::NewItem {
            source_sha256: fingerprint.sha256,
            staged_path: path.to_string_lossy().into_owned(),
        });
    }
    let store = initialize_items(temp.path(), items);
    let mut automation = FakeAutomation {
        scripted_snapshots: vec![
            Ok(vec![]),
            Err(ImportError::UiMismatch),
            Ok(vec![]),
            Err(ImportError::UiMismatch),
            Ok(vec![]),
            Err(ImportError::UiMismatch),
        ],
        ..FakeAutomation::default()
    };
    let mut runner = JobRunner::new(&store, temp.path().join("snapshots"), &mut automation);
    assert!(matches!(runner.run(None), Err(RunnerError::BatchPaused)));
    assert_eq!(automation.imports, 3);
    let pending = store.pending_items().unwrap();
    assert_eq!(
        pending
            .iter()
            .filter(|item| item.state == ItemState::Verifying)
            .count(),
        3
    );
    assert_eq!(
        pending
            .iter()
            .filter(|item| item.state == ItemState::Queued)
            .count(),
        1
    );
}

#[test]
fn three_snapshot_ui_mismatches_also_pause_without_importing() {
    let temp = tempdir().unwrap();
    let mut items = Vec::new();
    for index in 0..4 {
        let path = temp.path().join(format!("snapshot-{index}.png"));
        let fingerprint = tiny_png(&path);
        items.push(sticker_job::NewItem {
            source_sha256: fingerprint.sha256,
            staged_path: path.to_string_lossy().into_owned(),
        });
    }
    let store = initialize_items(temp.path(), items);
    let mut automation = FakeAutomation {
        mismatch_snapshots: 3,
        ..FakeAutomation::default()
    };
    let mut runner = JobRunner::new(&store, temp.path().join("snapshots"), &mut automation);
    assert!(matches!(runner.run(None), Err(RunnerError::BatchPaused)));
    assert_eq!(automation.imports, 0);
    assert_eq!(store.pending_items().unwrap().len(), 4);
}

#[test]
fn one_or_two_ui_mismatches_return_incomplete_instead_of_complete() {
    for mismatch_count in [1, 2] {
        let temp = tempdir().unwrap();
        let mut items = Vec::new();
        for index in 0..=mismatch_count {
            let path = temp
                .path()
                .join(format!("incomplete-{mismatch_count}-{index}.png"));
            let fingerprint = tiny_png(&path);
            items.push(sticker_job::NewItem {
                source_sha256: fingerprint.sha256,
                staged_path: path.to_string_lossy().into_owned(),
            });
        }
        let store = initialize_items(temp.path(), items);
        let mut automation = FakeAutomation {
            mismatch_snapshots: mismatch_count,
            ..FakeAutomation::default()
        };
        let exit = JobRunner::new(&store, temp.path().join("snapshots"), &mut automation)
            .run(None)
            .unwrap();
        assert_eq!(
            exit,
            BatchExit::Incomplete {
                remaining: mismatch_count
            }
        );
    }
}

#[test]
fn import_after_and_recovery_mismatches_each_return_incomplete() {
    let scenarios = ["import", "after", "recovery"];
    for scenario in scenarios {
        let temp = tempdir().unwrap();
        let staged = temp.path().join(format!("{scenario}.png"));
        let fingerprint = tiny_png(&staged);
        let store = initialize_items(
            temp.path(),
            vec![sticker_job::NewItem {
                source_sha256: fingerprint.sha256,
                staged_path: staged.to_string_lossy().into_owned(),
            }],
        );
        let snapshots = temp.path().join("snapshots");
        let mut automation = match scenario {
            "import" => FakeAutomation {
                mismatch_imports: 1,
                ..FakeAutomation::default()
            },
            "after" => FakeAutomation {
                scripted_snapshots: vec![Ok(vec![]), Err(ImportError::UiMismatch)],
                ..FakeAutomation::default()
            },
            "recovery" => FakeAutomation::default(),
            _ => unreachable!(),
        };
        if scenario == "recovery" {
            assert_eq!(
                JobRunner::new(&store, snapshots.clone(), &mut automation)
                    .run(Some(1))
                    .unwrap(),
                BatchExit::StoppedAfter(1)
            );
            automation.mismatch_snapshots = 1;
        }
        let exit = if scenario == "recovery" {
            JobRunner::new(&store, snapshots, &mut automation)
                .resume()
                .unwrap()
        } else {
            JobRunner::new(&store, snapshots, &mut automation)
                .run(None)
                .unwrap()
        };
        assert_eq!(exit, BatchExit::Incomplete { remaining: 1 });
        assert_eq!(
            store.pending_items().unwrap()[0].state,
            ItemState::Verifying
        );
    }
}

#[test]
fn terminal_unverified_items_report_finished_with_failures() {
    let temp = tempdir().unwrap();
    let staged = temp.path().join("unverified.png");
    let fingerprint = tiny_png(&staged);
    let store = initialize_items(
        temp.path(),
        vec![sticker_job::NewItem {
            source_sha256: fingerprint.sha256,
            staged_path: staged.to_string_lossy().into_owned(),
        }],
    );
    let mut automation = FakeAutomation::default();
    assert_eq!(
        JobRunner::new(&store, temp.path().join("snapshots"), &mut automation)
            .run(None)
            .unwrap(),
        BatchExit::FinishedWithFailures { failed: 1 }
    );
}

#[test]
fn a_fully_successful_item_resets_cross_stage_ui_mismatch_count() {
    let temp = tempdir().unwrap();
    let mut items = Vec::new();
    let mut fingerprint = None;
    for index in 0..4 {
        let staged = temp.path().join(format!("reset-{index}.png"));
        let current = tiny_png(&staged);
        fingerprint = Some(current.clone());
        items.push(sticker_job::NewItem {
            source_sha256: current.sha256,
            staged_path: staged.to_string_lossy().into_owned(),
        });
    }
    let store = initialize_items(temp.path(), items);
    let added = ScannedAsset {
        relative_path: "added.png".into(),
        fingerprint: fingerprint.unwrap(),
    };
    let mut automation = FakeAutomation {
        scripted_snapshots: vec![
            Err(ImportError::UiMismatch),
            Ok(vec![]),
            Ok(vec![added]),
            Err(ImportError::UiMismatch),
            Ok(vec![]),
        ],
        scripted_imports: vec![Ok(()), Err(ImportError::UiMismatch)],
        ..FakeAutomation::default()
    };
    assert_eq!(
        JobRunner::new(&store, temp.path().join("snapshots"), &mut automation)
            .run(None)
            .unwrap(),
        BatchExit::Incomplete { remaining: 3 }
    );
    assert_eq!(
        store
            .all_items()
            .unwrap()
            .iter()
            .filter(|item| item.state == ItemState::Verified)
            .count(),
        1
    );
}

#[test]
fn an_unverified_item_resets_ui_mismatch_count() {
    let temp = tempdir().unwrap();
    let mut items = Vec::new();
    for index in 0..4 {
        let staged = temp.path().join(format!("no-reset-{index}.png"));
        let fingerprint = tiny_png(&staged);
        items.push(sticker_job::NewItem {
            source_sha256: fingerprint.sha256,
            staged_path: staged.to_string_lossy().into_owned(),
        });
    }
    let store = initialize_items(temp.path(), items);
    let mut automation = FakeAutomation {
        scripted_snapshots: vec![
            Err(ImportError::UiMismatch),
            Ok(vec![]),
            Ok(vec![]),
            Err(ImportError::UiMismatch),
            Err(ImportError::UiMismatch),
        ],
        ..FakeAutomation::default()
    };
    assert_eq!(
        JobRunner::new(&store, temp.path().join("snapshots"), &mut automation)
            .run(None)
            .unwrap(),
        BatchExit::Incomplete { remaining: 3 }
    );
    assert_eq!(
        store
            .all_items()
            .unwrap()
            .iter()
            .filter(|item| item.state == ItemState::Unverified)
            .count(),
        1
    );
}

#[test]
fn three_consecutive_mismatches_across_before_import_and_after_pause() {
    let temp = tempdir().unwrap();
    let mut items = Vec::new();
    for index in 0..3 {
        let staged = temp.path().join(format!("mixed-{index}.png"));
        let fingerprint = tiny_png(&staged);
        items.push(sticker_job::NewItem {
            source_sha256: fingerprint.sha256,
            staged_path: staged.to_string_lossy().into_owned(),
        });
    }
    let store = initialize_items(temp.path(), items);
    let mut automation = FakeAutomation {
        scripted_snapshots: vec![
            Err(ImportError::UiMismatch),
            Ok(vec![]),
            Ok(vec![]),
            Err(ImportError::UiMismatch),
        ],
        scripted_imports: vec![Err(ImportError::UiMismatch), Ok(())],
        ..FakeAutomation::default()
    };
    assert!(matches!(
        JobRunner::new(&store, temp.path().join("snapshots"), &mut automation).run(None),
        Err(RunnerError::BatchPaused)
    ));
    let states = store
        .all_items()
        .unwrap()
        .into_iter()
        .map(|item| item.state)
        .collect::<Vec<_>>();
    assert_eq!(
        states,
        vec![
            ItemState::Queued,
            ItemState::Verifying,
            ItemState::Verifying
        ]
    );
}

fn tiny_png(path: &Path) -> MediaFingerprint {
    let image = image::RgbaImage::from_pixel(2, 2, image::Rgba([20, 40, 60, 255]));
    image.save(path).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o400)).unwrap();
    }
    sticker_core::fingerprint_bytes(&std::fs::read(path).unwrap()).unwrap()
}

#[test]
fn stop_after_importing_resumes_by_verifying_without_reimport() {
    let temp = tempdir().unwrap();
    let staged = temp.path().join("staged.png");
    let fingerprint = tiny_png(&staged);
    let store = initialize_items(
        temp.path(),
        vec![sticker_job::NewItem {
            source_sha256: fingerprint.sha256.clone(),
            staged_path: staged.to_string_lossy().into_owned(),
        }],
    );
    let id = store.all_items().unwrap()[0].id;
    let mut automation = FakeAutomation::default();
    let mut runner = JobRunner::new(&store, temp.path().join("snapshots"), &mut automation);
    assert_eq!(runner.run(Some(1)).unwrap(), BatchExit::StoppedAfter(1));
    assert_eq!(automation.imports, 0);

    let added = ScannedAsset {
        relative_path: "new.png".into(),
        fingerprint,
    };
    automation.snapshots.push(vec![added]);
    let mut resumed = JobRunner::new(&store, temp.path().join("snapshots"), &mut automation);
    assert_eq!(resumed.resume().unwrap(), BatchExit::Complete);
    assert_eq!(automation.imports, 0);
    assert_eq!(store.get_item(id).unwrap().state, ItemState::Verified);
}

#[cfg(unix)]
#[test]
fn resume_rejects_a_snapshot_directory_replaced_by_symlink() {
    use std::os::unix::fs::symlink;
    let temp = tempdir().unwrap();
    let staged = temp.path().join("symlink-staged.png");
    let fingerprint = tiny_png(&staged);
    let store = initialize_items(
        temp.path(),
        vec![sticker_job::NewItem {
            source_sha256: fingerprint.sha256.clone(),
            staged_path: staged.to_string_lossy().into_owned(),
        }],
    );
    let id = store.all_items().unwrap()[0].id;
    let snapshots = temp.path().join("snapshots");
    let mut automation = FakeAutomation::default();
    assert_eq!(
        JobRunner::new(&store, snapshots.clone(), &mut automation)
            .run(Some(1))
            .unwrap(),
        BatchExit::StoppedAfter(1)
    );
    let backup = temp.path().join("snapshot-backup");
    let replacement = temp.path().join("snapshot-replacement");
    std::fs::rename(&snapshots, &backup).unwrap();
    std::fs::create_dir(&replacement).unwrap();
    std::fs::copy(
        backup.join(format!("{id}-before.json")),
        replacement.join(format!("{id}-before.json")),
    )
    .unwrap();
    symlink(&replacement, &snapshots).unwrap();
    assert!(matches!(
        JobRunner::new(&store, snapshots, &mut automation).resume(),
        Err(RunnerError::InvalidSource)
    ));
    assert_eq!(automation.imports, 0);
}

#[test]
fn three_consecutive_ui_mismatches_pause_the_batch() {
    let temp = tempdir().unwrap();
    let mut items = Vec::new();
    for index in 0..4 {
        let path = temp.path().join(format!("{index}.png"));
        let fingerprint = tiny_png(&path);
        items.push(sticker_job::NewItem {
            source_sha256: fingerprint.sha256,
            staged_path: path.to_string_lossy().into_owned(),
        });
    }
    let store = initialize_items(temp.path(), items);
    let mut automation = FakeAutomation {
        mismatch_imports: 3,
        ..FakeAutomation::default()
    };
    let mut runner = JobRunner::new(&store, temp.path().join("snapshots"), &mut automation);
    assert!(matches!(runner.run(None), Err(RunnerError::BatchPaused)));
    assert_eq!(automation.imports, 3);
    assert_eq!(
        store
            .pending_items()
            .unwrap()
            .iter()
            .filter(|item| item.state == ItemState::Verifying)
            .count(),
        3
    );
    assert_eq!(
        store
            .pending_items()
            .unwrap()
            .iter()
            .filter(|item| item.state == ItemState::Queued)
            .count(),
        1
    );
}
