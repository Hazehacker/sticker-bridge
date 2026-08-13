use crate::{JobError, JobStore, StoredItem};
use macos_ax_client::ImportError;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use sticker_core::{ItemState, fingerprint_bytes};
use sticker_scan::{ScannedAsset, VerifyOutcome, verify_added_asset};
use thiserror::Error;

pub trait BatchAutomation {
    fn snapshot_target(&mut self) -> Result<Vec<ScannedAsset>, ImportError>;
    fn import(&mut self, staged_path: &Path) -> Result<(), ImportError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchExit {
    Complete,
    StoppedAfter(usize),
}

#[derive(Debug, Error)]
pub enum RunnerError {
    #[error("job persistence failed")]
    Job(#[from] JobError),
    #[error("snapshot persistence failed")]
    Io(#[from] std::io::Error),
    #[error("snapshot data is invalid")]
    SnapshotData(#[from] serde_json::Error),
    #[error("source media is invalid")]
    InvalidSource,
    #[error("target automation failed")]
    Automation(#[from] ImportError),
    #[error("batch paused after repeated target UI mismatch")]
    BatchPaused,
}

pub struct JobRunner<'a, A> {
    store: &'a JobStore,
    snapshots_dir: PathBuf,
    automation: &'a mut A,
}

impl<'a, A: BatchAutomation> JobRunner<'a, A> {
    pub fn new(store: &'a JobStore, snapshots_dir: PathBuf, automation: &'a mut A) -> Self {
        // Normalize the already-existing trusted parent (for example macOS `/var` ->
        // `/private/var`) without following a possibly attacker-created final component.
        let snapshots_dir = snapshots_dir
            .parent()
            .and_then(|parent| parent.canonicalize().ok())
            .zip(snapshots_dir.file_name())
            .map(|(parent, name)| parent.join(name))
            .unwrap_or(snapshots_dir);
        Self {
            store,
            snapshots_dir,
            automation,
        }
    }

    pub fn run(&mut self, stop_after: Option<usize>) -> Result<BatchExit, RunnerError> {
        self.process(false, stop_after)
    }

    pub fn resume(&mut self) -> Result<BatchExit, RunnerError> {
        self.process(true, None)
    }

    fn process(
        &mut self,
        recovering: bool,
        stop_after: Option<usize>,
    ) -> Result<BatchExit, RunnerError> {
        let mut importing_written = 0;
        let mut consecutive_ui_mismatches = 0;
        'items: for mut item in self.store.pending_items()? {
            if item.state == ItemState::Importing {
                if !recovering {
                    continue;
                }
                item = self.store.recover_item(item.id)?;
            }
            if item.state == ItemState::Verifying {
                match self.verify(&item) {
                    Ok(()) => consecutive_ui_mismatches = 0,
                    Err(RunnerError::Automation(ImportError::UiMismatch)) => {
                        consecutive_ui_mismatches += 1;
                        if consecutive_ui_mismatches == 3 {
                            return Err(RunnerError::BatchPaused);
                        }
                    }
                    Err(error) => return Err(error),
                }
                continue;
            }

            let before = match self.automation.snapshot_target() {
                Ok(snapshot) => snapshot,
                Err(ImportError::UiMismatch) => {
                    consecutive_ui_mismatches += 1;
                    if consecutive_ui_mismatches == 3 {
                        return Err(RunnerError::BatchPaused);
                    }
                    continue;
                }
                Err(error) => return Err(error.into()),
            };
            let before_path = self.snapshots_dir.join(format!("{}-before.json", item.id));
            atomic_snapshot_write(&before_path, &before)?;
            self.store
                .mark_import_started(item.id, path_text(&before_path)?)?;
            importing_written += 1;
            if stop_after == Some(importing_written) {
                return Ok(BatchExit::StoppedAfter(importing_written));
            }
            match self.automation.import(Path::new(&item.staged_path)) {
                Ok(()) => {}
                Err(ImportError::UiMismatch) => {
                    self.store
                        .transition(item.id, ItemState::Importing, ItemState::Verifying)?;
                    consecutive_ui_mismatches += 1;
                    if consecutive_ui_mismatches == 3 {
                        return Err(RunnerError::BatchPaused);
                    }
                    continue 'items;
                }
                Err(error) => return Err(error.into()),
            }
            self.store
                .transition(item.id, ItemState::Importing, ItemState::Verifying)?;
            item = self.store.get_item(item.id)?;
            match self.verify(&item) {
                Ok(()) => consecutive_ui_mismatches = 0,
                Err(RunnerError::Automation(ImportError::UiMismatch)) => {
                    consecutive_ui_mismatches += 1;
                    if consecutive_ui_mismatches == 3 {
                        return Err(RunnerError::BatchPaused);
                    }
                }
                Err(error) => return Err(error),
            }
        }
        Ok(BatchExit::Complete)
    }

    fn verify(&mut self, item: &StoredItem) -> Result<(), RunnerError> {
        let before_path = item
            .before_snapshot_path
            .as_deref()
            .ok_or(RunnerError::InvalidSource)?;
        let expected_before_path = self.snapshots_dir.join(format!("{}-before.json", item.id));
        reject_symlink_components(Path::new(before_path))?;
        if Path::new(before_path) != expected_before_path {
            return Err(RunnerError::InvalidSource);
        }
        let before: Vec<ScannedAsset> = serde_json::from_slice(&fs::read(before_path)?)?;
        let expected = fingerprint_bytes(&fs::read(&item.staged_path)?)
            .map_err(|_| RunnerError::InvalidSource)?;
        if expected.sha256 != item.source_sha256 {
            return Err(RunnerError::InvalidSource);
        }
        let after = self.automation.snapshot_target()?;
        let after_path = self.snapshots_dir.join(format!("{}-after.json", item.id));
        atomic_snapshot_write(&after_path, &after)?;
        let outcome = verify_added_asset(&before, &after, &expected);
        let (state, label) = match outcome {
            VerifyOutcome::Verified { .. } => (ItemState::Verified, "Verified"),
            VerifyOutcome::Missing => (ItemState::Unverified, "Missing"),
            VerifyOutcome::Ambiguous { .. } => (ItemState::Unverified, "Ambiguous"),
        };
        self.store.finish_verification(item.id, state, label)?;
        Ok(())
    }
}

fn atomic_snapshot_write(path: &Path, value: &[ScannedAsset]) -> Result<(), RunnerError> {
    let parent = path.parent().ok_or(RunnerError::InvalidSource)?;
    reject_symlink_components(parent)?;
    fs::create_dir_all(parent)?;
    reject_symlink_components(path)?;
    // Exact hashes remain only in ignored local evidence; public logs and reports redact them.
    let bytes = serde_json::to_vec(value)?;
    let temporary = parent.join(format!(".snapshot-{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| -> std::io::Result<()> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        fs::rename(&temporary, path)?;
        fs::File::open(parent)?.sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result.map_err(RunnerError::Io)
}

fn path_text(path: &Path) -> Result<&str, RunnerError> {
    path.to_str().ok_or(RunnerError::InvalidSource)
}

fn reject_symlink_components(path: &Path) -> Result<(), RunnerError> {
    let mut current = PathBuf::new();
    for component in path.components() {
        current.push(component.as_os_str());
        match fs::symlink_metadata(&current) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(RunnerError::InvalidSource);
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}
