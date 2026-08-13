use image::{DynamicImage, ImageBuffer, ImageFormat, Rgba};
use std::{
    fs,
    io::Cursor,
    path::{Path, PathBuf},
};
use sticker_scan::{ScanError, discover_qq_personal_emoji, scan_media_tree};
use tempfile::tempdir;

fn write_png(path: &Path, color: [u8; 4]) {
    let image = DynamicImage::ImageRgba8(ImageBuffer::from_pixel(8, 8, Rgba(color)));
    let mut bytes = Cursor::new(Vec::new());
    image.write_to(&mut bytes, ImageFormat::Png).unwrap();
    fs::write(path, bytes.into_inner()).unwrap();
}

#[test]
fn finds_ori_below_personal_emoji_without_account_assumptions() {
    let root = tempdir().unwrap();
    let ori = root
        .path()
        .join("opaque-account/nt_data/Emoji/personal_emoji/Ori");
    fs::create_dir_all(&ori).unwrap();

    assert_eq!(discover_qq_personal_emoji(root.path()).unwrap(), ori);
}

#[test]
fn reports_zero_qq_roots_as_ambiguous() {
    let root = tempdir().unwrap();

    assert!(matches!(
        discover_qq_personal_emoji(root.path()),
        Err(ScanError::AmbiguousQqRoots(0))
    ));
}

#[test]
fn reports_multiple_qq_roots_as_ambiguous() {
    let root = tempdir().unwrap();
    for account in ["first-account", "second-account"] {
        fs::create_dir_all(
            root.path()
                .join(account)
                .join("nt_data/Emoji/personal_emoji/Ori"),
        )
        .unwrap();
    }

    assert!(matches!(
        discover_qq_personal_emoji(root.path()),
        Err(ScanError::AmbiguousQqRoots(2))
    ));
}

#[test]
fn rejects_ori_without_nt_data_and_emoji_ancestors() {
    let root = tempdir().unwrap();
    fs::create_dir_all(root.path().join("opaque/personal_emoji/Ori")).unwrap();

    assert!(matches!(
        discover_qq_personal_emoji(root.path()),
        Err(ScanError::AmbiguousQqRoots(0))
    ));
}

#[test]
fn rejects_ori_with_a_broken_immediate_ancestor_chain() {
    let root = tempdir().unwrap();
    fs::create_dir_all(
        root.path()
            .join("opaque/nt_data/extra/Emoji/personal_emoji/Ori"),
    )
    .unwrap();

    assert!(matches!(
        discover_qq_personal_emoji(root.path()),
        Err(ScanError::AmbiguousQqRoots(0))
    ));
}

#[test]
fn scan_is_read_only_and_ignores_non_media() {
    let root = tempdir().unwrap();
    let media_path = root.path().join("emoji-without-extension");
    write_png(&media_path, [1, 2, 3, 255]);
    fs::write(root.path().join("notes.txt"), b"not-media").unwrap();
    let before = fs::metadata(&media_path).unwrap().modified().unwrap();

    let assets = scan_media_tree(root.path()).unwrap();

    let after = fs::metadata(&media_path).unwrap().modified().unwrap();
    assert_eq!(assets.len(), 1);
    assert_eq!(before, after);
    assert!(!assets[0].relative_path.is_absolute());
}

#[test]
fn scan_results_are_sorted_by_relative_path() {
    let root = tempdir().unwrap();
    fs::create_dir(root.path().join("nested")).unwrap();
    write_png(&root.path().join("z-last"), [9, 8, 7, 255]);
    write_png(&root.path().join("nested/a-first"), [6, 5, 4, 255]);

    let paths: Vec<_> = scan_media_tree(root.path())
        .unwrap()
        .into_iter()
        .map(|asset| asset.relative_path)
        .collect();

    assert_eq!(
        paths,
        vec![PathBuf::from("nested/a-first"), PathBuf::from("z-last")]
    );
}

#[test]
fn missing_scan_root_propagates_walk_error() {
    let root = tempdir().unwrap();
    let missing = root.path().join("missing");

    assert!(matches!(scan_media_tree(&missing), Err(ScanError::Walk(_))));
}
