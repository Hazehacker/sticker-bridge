use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};
use sticker_core::{MediaFingerprint, fingerprint_bytes};
use thiserror::Error;
use walkdir::WalkDir;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScannedAsset {
    pub relative_path: PathBuf,
    pub fingerprint: MediaFingerprint,
}

#[derive(Debug, Error)]
pub enum ScanError {
    #[error("expected exactly one QQ personal_emoji/Ori directory, found {0}")]
    AmbiguousQqRoots(usize),
    #[error("failed to read media: {0}")]
    Io(#[from] std::io::Error),
    #[error("walk failed: {0}")]
    Walk(#[from] walkdir::Error),
}

pub fn scan_media_tree(root: &Path) -> Result<Vec<ScannedAsset>, ScanError> {
    let mut assets = Vec::new();

    for entry in WalkDir::new(root).follow_links(false) {
        let entry = entry?;
        if !entry.file_type().is_file() {
            continue;
        }

        let bytes = fs::read(entry.path())?;
        let Ok(fingerprint) = fingerprint_bytes(&bytes) else {
            continue;
        };
        let relative_path = entry
            .path()
            .strip_prefix(root)
            .expect("WalkDir entries are rooted at the scan root")
            .to_path_buf();
        assets.push(ScannedAsset {
            relative_path,
            fingerprint,
        });
    }

    assets.sort_by(|left, right| left.relative_path.cmp(&right.relative_path));
    Ok(assets)
}
