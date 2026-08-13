use std::{
    path::Path,
    sync::{Arc, Barrier},
};

use macos_ax_client::ImportError;
use sticker_core::{ItemState, MediaFingerprint};
use sticker_job::{BatchAutomation, BatchExit, JobRunner, JobStore, RunnerError};
use sticker_scan::ScannedAsset;
use tempfile::tempdir;

#[test]
fn interrupted_import_resumes_at_verification() {
    let temp = tempdir().unwrap();
    let store = JobStore::open(&temp.path().join("job.sqlite3")).unwrap();
    let item = store
        .create_item("source-sha", "/private/tmp/staged.png", ItemState::Queued)
        .unwrap();
    store
        .mark_import_started(item, "/private/tmp/before.json")
        .unwrap();
    let recovered = store.recover_item(item).unwrap();
    assert_eq!(recovered.state, ItemState::Verifying);
    assert_eq!(recovered.import_attempts, 1);
    assert_eq!(
        recovered.before_snapshot_path.as_deref(),
        Some("/private/tmp/before.json")
    );
}

#[test]
fn create_item_is_idempotent_and_transition_is_optimistic() {
    let temp = tempdir().unwrap();
    let store = JobStore::open(&temp.path().join("job.sqlite3")).unwrap();
    let first = store
        .create_item("source-sha", "/private/tmp/staged.png", ItemState::Queued)
        .unwrap();
    let second = store
        .create_item("source-sha", "/private/tmp/staged.png", ItemState::Queued)
        .unwrap();
    assert_eq!(first, second);
    store
        .transition(first, ItemState::Queued, ItemState::Importing)
        .unwrap();
    assert!(matches!(
        store.transition(first, ItemState::Queued, ItemState::Importing),
        Err(sticker_job::JobError::ConcurrentStateChange)
    ));
}

#[test]
fn concurrent_connections_create_the_same_idempotent_item() {
    let temp = tempdir().unwrap();
    let db = temp.path().join("job.sqlite3");
    JobStore::open(&db).unwrap();
    let barrier = Arc::new(Barrier::new(2));
    let handles: Vec<_> = (0..2)
        .map(|_| {
            let db = db.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                let store = JobStore::open(&db).unwrap();
                barrier.wait();
                store
                    .create_item("same-sha", "/tmp/same.png", ItemState::Queued)
                    .unwrap()
            })
        })
        .collect();
    let ids: Vec<_> = handles
        .into_iter()
        .map(|handle| handle.join().unwrap())
        .collect();
    assert_eq!(ids[0], ids[1]);
}

#[derive(Default)]
struct FakeAutomation {
    snapshots: Vec<Vec<ScannedAsset>>,
    scripted_snapshots: Vec<Result<Vec<ScannedAsset>, ImportError>>,
    imports: usize,
    mismatch_imports: usize,
    mismatch_snapshots: usize,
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

    fn import(&mut self, _staged_path: &Path) -> Result<(), ImportError> {
        self.imports += 1;
        if self.mismatch_imports > 0 {
            self.mismatch_imports -= 1;
            Err(ImportError::UiMismatch)
        } else {
            Ok(())
        }
    }
}

#[test]
fn after_snapshot_mismatches_leave_items_verifying_before_pause() {
    let temp = tempdir().unwrap();
    let store = JobStore::open(&temp.path().join("job.sqlite3")).unwrap();
    for index in 0..4 {
        let path = temp.path().join(format!("after-{index}.png"));
        let fingerprint = tiny_png(&path);
        store
            .create_item(
                &fingerprint.sha256,
                path.to_str().unwrap(),
                ItemState::Queued,
            )
            .unwrap();
    }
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
    let store = JobStore::open(&temp.path().join("job.sqlite3")).unwrap();
    for index in 0..4 {
        let path = temp.path().join(format!("snapshot-{index}.png"));
        let fingerprint = tiny_png(&path);
        store
            .create_item(
                &fingerprint.sha256,
                path.to_str().unwrap(),
                ItemState::Queued,
            )
            .unwrap();
    }
    let mut automation = FakeAutomation {
        mismatch_snapshots: 3,
        ..FakeAutomation::default()
    };
    let mut runner = JobRunner::new(&store, temp.path().join("snapshots"), &mut automation);
    assert!(matches!(runner.run(None), Err(RunnerError::BatchPaused)));
    assert_eq!(automation.imports, 0);
    assert_eq!(store.pending_items().unwrap().len(), 4);
}

fn tiny_png(path: &Path) -> MediaFingerprint {
    let image = image::RgbaImage::from_pixel(2, 2, image::Rgba([20, 40, 60, 255]));
    image.save(path).unwrap();
    sticker_core::fingerprint_bytes(&std::fs::read(path).unwrap()).unwrap()
}

#[test]
fn stop_after_importing_resumes_by_verifying_without_reimport() {
    let temp = tempdir().unwrap();
    let staged = temp.path().join("staged.png");
    let fingerprint = tiny_png(&staged);
    let store = JobStore::open(&temp.path().join("job.sqlite3")).unwrap();
    let id = store
        .create_item(
            &fingerprint.sha256,
            staged.to_str().unwrap(),
            ItemState::Queued,
        )
        .unwrap();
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
    let store = JobStore::open(&temp.path().join("job.sqlite3")).unwrap();
    let id = store
        .create_item(
            &fingerprint.sha256,
            staged.to_str().unwrap(),
            ItemState::Queued,
        )
        .unwrap();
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
    let store = JobStore::open(&temp.path().join("job.sqlite3")).unwrap();
    for index in 0..4 {
        let path = temp.path().join(format!("{index}.png"));
        let fingerprint = tiny_png(&path);
        store
            .create_item(
                &fingerprint.sha256,
                path.to_str().unwrap(),
                ItemState::Queued,
            )
            .unwrap();
    }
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
