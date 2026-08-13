use image::{
    Delay, DynamicImage, ExtendedColorType, Frame, ImageBuffer, ImageEncoder, ImageFormat, Rgba,
    codecs::{gif::GifEncoder, webp::WebPEncoder},
};
use std::io::Cursor;
use sticker_core::{MediaFingerprint, MediaKind, fingerprint_bytes};
use webp_animation::prelude::Encoder;

fn png(color: [u8; 4]) -> Vec<u8> {
    let image = DynamicImage::ImageRgba8(ImageBuffer::from_pixel(16, 16, Rgba(color)));
    let mut bytes = Cursor::new(Vec::new());
    image.write_to(&mut bytes, ImageFormat::Png).unwrap();
    bytes.into_inner()
}

fn gif() -> Vec<u8> {
    let mut bytes = Vec::new();
    {
        let mut encoder = GifEncoder::new(&mut bytes);
        let first = Frame::from_parts(
            ImageBuffer::from_pixel(16, 16, Rgba([255, 0, 0, 255])),
            0,
            0,
            Delay::from_numer_denom_ms(100, 1),
        );
        let second = Frame::from_parts(
            ImageBuffer::from_pixel(16, 16, Rgba([0, 0, 255, 255])),
            0,
            0,
            Delay::from_numer_denom_ms(100, 1),
        );
        encoder.encode_frames([first, second]).unwrap();
    }
    bytes
}

fn animated_webp() -> Vec<u8> {
    let red = [255, 0, 0, 255].repeat(16 * 16);
    let blue = [0, 0, 255, 255].repeat(16 * 16);
    let mut encoder = Encoder::new((16, 16)).unwrap();
    encoder.add_frame(&red, 0).unwrap();
    encoder.add_frame(&blue, 100).unwrap();
    encoder.finalize(200).unwrap().to_vec()
}

fn static_webp() -> Vec<u8> {
    let pixels = [255, 0, 0, 255].repeat(16 * 16);
    let mut bytes = Vec::new();
    WebPEncoder::new_lossless(&mut bytes)
        .write_image(&pixels, 16, 16, ExtendedColorType::Rgba8)
        .unwrap();
    bytes
}

fn single_frame_gif() -> Vec<u8> {
    let mut bytes = Vec::new();
    {
        let mut encoder = GifEncoder::new(&mut bytes);
        let frame = Frame::from_parts(
            ImageBuffer::from_pixel(16, 16, Rgba([255, 0, 0, 255])),
            0,
            0,
            Delay::from_numer_denom_ms(100, 1),
        );
        encoder.encode_frame(frame).unwrap();
    }
    bytes
}

#[test]
fn exact_hash_is_stable_and_distinguishes_content() {
    let red_a = fingerprint_bytes(&png([255, 0, 0, 255])).unwrap();
    let red_b = fingerprint_bytes(&png([255, 0, 0, 255])).unwrap();
    let blue = fingerprint_bytes(&png([0, 0, 255, 255])).unwrap();
    assert_eq!(red_a.sha256, red_b.sha256);
    assert_ne!(red_a.sha256, blue.sha256);
    assert_eq!(red_a.kind, MediaKind::Static);
}

#[test]
fn animation_fingerprint_contains_every_decoded_frame() {
    let animated = fingerprint_bytes(&gif()).unwrap();
    assert_eq!(animated.kind, MediaKind::Animated);
    assert_eq!(animated.frame_count, 2);
    assert_eq!(animated.duration_ms, 200);
    assert_eq!(animated.frame_hashes.len(), 2);
}

#[test]
fn different_solid_colors_do_not_match_after_transcoding() {
    let red = fingerprint_bytes(&png([255, 0, 0, 255])).unwrap();
    let blue = fingerprint_bytes(&png([0, 0, 255, 255])).unwrap();
    assert!(!red.matches_transcoded(&blue));
}

#[test]
fn animated_webp_uses_the_same_animation_fingerprint_model() {
    let animated = fingerprint_bytes(&animated_webp()).unwrap();
    assert_eq!(animated.format, "webp");
    assert_eq!(animated.kind, MediaKind::Animated);
    assert_eq!(animated.frame_count, 2);
    assert_eq!(animated.duration_ms, 200);
    assert_eq!(animated.frame_hashes.len(), 2);
}

#[test]
fn static_webp_uses_the_static_fingerprint_model() {
    let fingerprint = fingerprint_bytes(&static_webp()).unwrap();
    assert_eq!(fingerprint.format, "webp");
    assert_eq!(fingerprint.kind, MediaKind::Static);
    assert_eq!(fingerprint.frame_count, 1);
    assert_eq!(fingerprint.duration_ms, 0);
    assert_eq!(fingerprint.frame_hashes.len(), 1);
}

#[test]
fn single_frame_gif_uses_the_static_fingerprint_model() {
    let fingerprint = fingerprint_bytes(&single_frame_gif()).unwrap();
    assert_eq!(fingerprint.format, "gif");
    assert_eq!(fingerprint.kind, MediaKind::Static);
    assert_eq!(fingerprint.frame_count, 1);
    assert_eq!(fingerprint.duration_ms, 0);
    assert_eq!(fingerprint.frame_hashes.len(), 1);
}

fn animated_fingerprint(frame_hashes: Vec<u64>) -> MediaFingerprint {
    MediaFingerprint {
        sha256: "test".to_owned(),
        format: "gif".to_owned(),
        width: 16,
        height: 16,
        kind: MediaKind::Animated,
        frame_count: frame_hashes.len(),
        duration_ms: 300,
        frame_hashes,
    }
}

fn static_fingerprint(frame_hashes: Vec<u64>) -> MediaFingerprint {
    MediaFingerprint {
        sha256: "test".to_owned(),
        format: "png".to_owned(),
        width: 16,
        height: 16,
        kind: MediaKind::Static,
        frame_count: frame_hashes.len(),
        duration_ms: 0,
        frame_hashes,
    }
}

#[test]
fn animated_fingerprints_match_when_one_has_an_extra_middle_frame() {
    let shorter = animated_fingerprint(vec![0, 0xff]);
    let longer = animated_fingerprint(vec![0, 0xff_0000, 0xff]);
    assert!(shorter.matches_transcoded(&longer));
    assert!(longer.matches_transcoded(&shorter));
}

#[test]
fn animated_fingerprints_reject_a_changed_shared_frame_after_skipping_one() {
    let shorter = animated_fingerprint(vec![0, 0xff]);
    let longer = animated_fingerprint(vec![0, 0xff_0000, u64::MAX]);
    assert!(!shorter.matches_transcoded(&longer));
}

#[test]
fn transcoding_match_rejects_inconsistent_frame_metadata() {
    let mut inconsistent = animated_fingerprint(vec![0b0001, 0b0010]);
    inconsistent.frame_count = 3;
    let valid = animated_fingerprint(vec![0b0001, 0b0010]);
    assert!(!inconsistent.matches_transcoded(&valid));
}

#[test]
fn transcoding_match_rejects_static_fingerprint_without_a_frame() {
    let invalid = static_fingerprint(vec![]);
    let valid = static_fingerprint(vec![0]);
    assert!(!invalid.matches_transcoded(&valid));
}

#[test]
fn transcoding_match_rejects_animated_fingerprint_with_one_frame() {
    let invalid = animated_fingerprint(vec![0]);
    let valid = animated_fingerprint(vec![0, 0]);
    assert!(!invalid.matches_transcoded(&valid));
}

#[test]
fn transcoding_match_rejects_static_fingerprint_with_multiple_frames() {
    let invalid = static_fingerprint(vec![0, 0]);
    let valid = static_fingerprint(vec![0]);
    assert!(!invalid.matches_transcoded(&valid));
}
