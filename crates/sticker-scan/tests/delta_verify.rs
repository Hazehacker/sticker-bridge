use std::path::PathBuf;

use sticker_core::{MediaFingerprint, MediaKind};
use sticker_scan::{ScannedAsset, VerifyOutcome, verify_added_asset};

fn asset(path: &str, sha: &str, frame_hash: u64) -> ScannedAsset {
    ScannedAsset {
        relative_path: PathBuf::from(path),
        fingerprint: MediaFingerprint {
            sha256: sha.to_owned(),
            format: "png".to_owned(),
            width: 64,
            height: 64,
            kind: MediaKind::Static,
            frame_count: 1,
            duration_ms: 0,
            frame_hashes: vec![frame_hash],
        },
    }
}

#[test]
fn one_new_exact_hash_is_verified() {
    let expected = asset("source", "abc", 7).fingerprint;
    let outcome = verify_added_asset(&[], &[asset("new", "abc", 7)], &expected);

    assert_eq!(
        outcome,
        VerifyOutcome::Verified {
            relative_path: PathBuf::from("new")
        }
    );
}

#[test]
fn one_new_transcoded_candidate_is_verified() {
    let expected = asset("source", "abc", 7).fingerprint;
    let outcome = verify_added_asset(&[], &[asset("transcoded", "different", 3)], &expected);

    assert_eq!(
        outcome,
        VerifyOutcome::Verified {
            relative_path: PathBuf::from("transcoded")
        }
    );
}

#[test]
fn multiple_equivalent_candidates_are_unverified() {
    let expected = asset("source", "abc", 7).fingerprint;
    let after = [asset("one", "x", 7), asset("two", "y", 7)];

    assert_eq!(
        verify_added_asset(&[], &after, &expected),
        VerifyOutcome::Ambiguous { candidates: 2 }
    );
}

#[test]
fn exact_and_transcoded_candidates_are_ambiguous() {
    let expected = asset("source", "abc", 7).fingerprint;
    let after = [
        asset("exact", "abc", 7),
        asset("transcoded", "different", 3),
    ];

    assert_eq!(
        verify_added_asset(&[], &after, &expected),
        VerifyOutcome::Ambiguous { candidates: 2 }
    );
}

#[test]
fn existing_target_item_is_not_counted_as_new() {
    let expected = asset("source", "abc", 7).fingerprint;
    let existing = asset("old", "abc", 7);

    assert_eq!(
        verify_added_asset(
            std::slice::from_ref(&existing),
            std::slice::from_ref(&existing),
            &expected,
        ),
        VerifyOutcome::Missing
    );
}

#[test]
fn changed_content_at_an_existing_path_is_not_counted_as_new() {
    let expected = asset("source", "abc", 7).fingerprint;
    let before = [asset("old", "previous", 1)];
    let after = [asset("old", "abc", 7)];

    assert_eq!(
        verify_added_asset(&before, &after, &expected),
        VerifyOutcome::Missing
    );
}

#[test]
fn malformed_visual_fingerprint_does_not_match_as_transcoded() {
    let mut malformed = asset("malformed", "different", 7);
    malformed.fingerprint.frame_count = 2;
    let expected = asset("source", "abc", 7).fingerprint;

    assert_eq!(
        verify_added_asset(&[], &[malformed], &expected),
        VerifyOutcome::Missing
    );
}

#[test]
fn malformed_candidate_with_matching_sha_is_missing() {
    let mut malformed = asset("new", "abc", 7);
    malformed.fingerprint.frame_count = 2;
    let expected = asset("source", "abc", 7).fingerprint;

    assert_eq!(
        verify_added_asset(&[], &[malformed], &expected),
        VerifyOutcome::Missing
    );
}

#[test]
fn malformed_expected_with_matching_sha_is_missing() {
    let mut expected = asset("source", "abc", 7).fingerprint;
    expected.frame_count = 2;

    assert_eq!(
        verify_added_asset(&[], &[asset("new", "abc", 7)], &expected),
        VerifyOutcome::Missing
    );
}

#[test]
fn duplicate_new_path_with_one_matching_row_is_ambiguous() {
    let expected = asset("source", "abc", 7).fingerprint;
    let after = [asset("new", "abc", 7), asset("new", "different", u64::MAX)];

    assert_eq!(
        verify_added_asset(&[], &after, &expected),
        VerifyOutcome::Ambiguous { candidates: 2 }
    );
}

#[test]
fn duplicate_new_path_with_two_matching_rows_is_ambiguous() {
    let expected = asset("source", "abc", 7).fingerprint;
    let after = [asset("new", "abc", 7), asset("new", "different", 3)];

    assert_eq!(
        verify_added_asset(&[], &after, &expected),
        VerifyOutcome::Ambiguous { candidates: 2 }
    );
}
