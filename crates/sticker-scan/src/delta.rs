use std::{collections::HashSet, path::PathBuf};

use serde::{Deserialize, Serialize};
use sticker_core::MediaFingerprint;

use crate::ScannedAsset;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum VerifyOutcome {
    Verified { relative_path: PathBuf },
    Missing,
    Ambiguous { candidates: usize },
}

pub fn verify_added_asset(
    before: &[ScannedAsset],
    after: &[ScannedAsset],
    expected: &MediaFingerprint,
) -> VerifyOutcome {
    let old_paths: HashSet<&PathBuf> = before.iter().map(|asset| &asset.relative_path).collect();
    let candidates: Vec<&ScannedAsset> = after
        .iter()
        .filter(|asset| !old_paths.contains(&asset.relative_path))
        .filter(|asset| {
            asset.fingerprint.sha256 == expected.sha256
                || expected.matches_transcoded(&asset.fingerprint)
        })
        .collect();

    match candidates.as_slice() {
        [only] => VerifyOutcome::Verified {
            relative_path: only.relative_path.clone(),
        },
        [] => VerifyOutcome::Missing,
        many => VerifyOutcome::Ambiguous {
            candidates: many.len(),
        },
    }
}
