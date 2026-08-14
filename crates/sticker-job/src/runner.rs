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
    Incomplete { remaining: usize },
    FinishedWithFailures { failed: usize },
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
                    Ok(_) => consecutive_ui_mismatches = 0,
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
            let before_json = serde_json::to_vec(&before)?;
            atomic_snapshot_write(&before_path, &before_json)?;
            self.store
                .mark_import_started(item.id, path_text(&before_path)?, &before_json)?;
            importing_written += 1;
            if stop_after == Some(importing_written) {
                return Ok(BatchExit::StoppedAfter(importing_written));
            }
            let stage_guard = validate_staged_item(&item)?;
            let import_result = self.automation.import(Path::new(&item.staged_path));
            let stage_after_import = validate_staged_item(&item)?;
            if stage_guard.identity != stage_after_import.identity {
                return Err(RunnerError::InvalidSource);
            }
            drop(stage_guard);
            match import_result {
                Ok(()) => {}
                Err(ImportError::UiMismatch) => {
                    self.store.mark_import_finished(item.id)?;
                    consecutive_ui_mismatches += 1;
                    if consecutive_ui_mismatches == 3 {
                        return Err(RunnerError::BatchPaused);
                    }
                    continue 'items;
                }
                Err(error) => return Err(error.into()),
            }
            self.store.mark_import_finished(item.id)?;
            item = self.store.get_item(item.id)?;
            match self.verify(&item) {
                Ok(_) => consecutive_ui_mismatches = 0,
                Err(RunnerError::Automation(ImportError::UiMismatch)) => {
                    consecutive_ui_mismatches += 1;
                    if consecutive_ui_mismatches == 3 {
                        return Err(RunnerError::BatchPaused);
                    }
                }
                Err(error) => return Err(error),
            }
        }
        let remaining = self.store.pending_items()?.len();
        if remaining > 0 {
            return Ok(BatchExit::Incomplete { remaining });
        }
        let failed = self
            .store
            .all_items()?
            .into_iter()
            .filter(|item| matches!(item.state, ItemState::Unverified | ItemState::Failed))
            .count();
        if failed > 0 {
            Ok(BatchExit::FinishedWithFailures { failed })
        } else {
            Ok(BatchExit::Complete)
        }
    }

    fn verify(&mut self, item: &StoredItem) -> Result<bool, RunnerError> {
        let before_path = item
            .before_snapshot_path
            .as_deref()
            .ok_or(RunnerError::InvalidSource)?;
        let expected_before_path = self.snapshots_dir.join(format!("{}-before.json", item.id));
        reject_symlink_components(Path::new(before_path))?;
        if Path::new(before_path) != expected_before_path {
            return Err(RunnerError::InvalidSource);
        }
        let stored_json = item
            .before_snapshot_json
            .as_deref()
            .ok_or(RunnerError::InvalidSource)?;
        let evidence_json = read_snapshot_no_follow(Path::new(before_path))?;
        if evidence_json.len() != item.before_snapshot_len.ok_or(RunnerError::InvalidSource)?
            || evidence_json != stored_json
        {
            return Err(RunnerError::InvalidSource);
        }
        let before: Vec<ScannedAsset> = serde_json::from_slice(stored_json)?;
        let expected = validate_staged_item(item)?.fingerprint;
        if expected.sha256 != item.source_sha256 {
            return Err(RunnerError::InvalidSource);
        }
        let after = self.automation.snapshot_target()?;
        let after_path = self.snapshots_dir.join(format!("{}-after.json", item.id));
        atomic_snapshot_write(&after_path, &serde_json::to_vec(&after)?)?;
        let outcome = verify_added_asset(&before, &after, &expected);
        let (state, label) = match outcome {
            VerifyOutcome::Verified { .. } => (ItemState::Verified, "Verified"),
            VerifyOutcome::Missing => (ItemState::Unverified, "Missing"),
            VerifyOutcome::Ambiguous { .. } => (ItemState::Unverified, "Ambiguous"),
        };
        self.store.finish_verification(item.id, state, label)?;
        Ok(state == ItemState::Verified)
    }
}

fn atomic_snapshot_write(path: &Path, bytes: &[u8]) -> Result<(), RunnerError> {
    let parent = path.parent().ok_or(RunnerError::InvalidSource)?;
    reject_symlink_components(parent)?;
    fs::create_dir_all(parent)?;
    reject_symlink_components(path)?;
    // Exact hashes remain only in ignored local evidence; public logs and reports redact them.
    let temporary = parent.join(format!(".snapshot-{}.tmp", uuid::Uuid::new_v4()));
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
    result.map_err(RunnerError::Io)
}

fn read_snapshot_no_follow(path: &Path) -> Result<Vec<u8>, RunnerError> {
    reject_symlink_components(path)?;
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err(RunnerError::InvalidSource);
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    let mut file = options.open(path)?;
    let opened = file.metadata()?;
    if !opened.is_file() {
        return Err(RunnerError::InvalidSource);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.nlink() != 1
            || opened.nlink() != 1
            || metadata.dev() != opened.dev()
            || metadata.ino() != opened.ino()
        {
            return Err(RunnerError::InvalidSource);
        }
    }
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut file, &mut bytes)?;
    if u64::try_from(bytes.len()).map_err(|_| RunnerError::InvalidSource)? != opened.len() {
        return Err(RunnerError::InvalidSource);
    }
    Ok(bytes)
}

struct ValidatedStage {
    _file: fs::File,
    identity: same_file::Handle,
    fingerprint: sticker_core::MediaFingerprint,
}

fn validate_staged_item(item: &StoredItem) -> Result<ValidatedStage, RunnerError> {
    let path = Path::new(&item.staged_path);
    reject_symlink_components(path)?;
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err(RunnerError::InvalidSource);
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    let mut file = options.open(path)?;
    let opened = file.metadata()?;
    if !opened.is_file() {
        return Err(RunnerError::InvalidSource);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        if metadata.nlink() != 1
            || opened.nlink() != 1
            || metadata.permissions().mode() & 0o777 != 0o400
            || opened.permissions().mode() & 0o777 != 0o400
            || metadata.dev() != opened.dev()
            || metadata.ino() != opened.ino()
        {
            return Err(RunnerError::InvalidSource);
        }
    }
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut file, &mut bytes)?;
    if u64::try_from(bytes.len()).map_err(|_| RunnerError::InvalidSource)? != opened.len() {
        return Err(RunnerError::InvalidSource);
    }
    let fingerprint = fingerprint_bytes(&bytes).map_err(|_| RunnerError::InvalidSource)?;
    if fingerprint.sha256 != item.source_sha256 {
        return Err(RunnerError::InvalidSource);
    }
    let identity =
        same_file::Handle::from_file(file.try_clone()?).map_err(|_| RunnerError::InvalidSource)?;
    Ok(ValidatedStage {
        _file: file,
        identity,
        fingerprint,
    })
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
