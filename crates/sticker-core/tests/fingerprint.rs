use image::{Delay, DynamicImage, Frame, ImageBuffer, ImageFormat, Rgba, codecs::gif::GifEncoder};
use std::io::Cursor;
use sticker_core::{MediaKind, fingerprint_bytes};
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
