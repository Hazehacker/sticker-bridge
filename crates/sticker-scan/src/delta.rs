use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};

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
    if !expected.is_consistent() {
        return VerifyOutcome::Missing;
    }

    let after_path_counts = after.iter().fold(HashMap::new(), |mut counts, asset| {
        *counts.entry(&asset.relative_path).or_insert(0_usize) += 1;
        counts
    });
    // A duplicate path makes the snapshot internally contradictory. Reject the whole
    // snapshot instead of selecting a potentially stale or conflicting row.
    if let Some(candidates) = after.iter().find_map(|asset| {
        let count = after_path_counts[&asset.relative_path];
        (count > 1).then_some(count)
    }) {
        return VerifyOutcome::Ambiguous { candidates };
    }

    let old_paths: HashSet<&PathBuf> = before.iter().map(|asset| &asset.relative_path).collect();
    let candidates: Vec<&ScannedAsset> = after
        .iter()
        .filter(|asset| !old_paths.contains(&asset.relative_path))
        .filter(|asset| {
            asset.fingerprint.is_consistent()
                && (asset.fingerprint.sha256 == expected.sha256
                    || expected.matches_transcoded(&asset.fingerprint))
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
