use image::{AnimationDecoder, DynamicImage, GenericImageView, ImageFormat, ImageReader};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{BufReader, Cursor};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MediaKind {
    Static,
    Animated,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaFingerprint {
    pub sha256: String,
    pub format: String,
    pub width: u32,
    pub height: u32,
    pub kind: MediaKind,
    pub frame_count: usize,
    pub duration_ms: u64,
    pub frame_hashes: Vec<u64>,
}

impl MediaFingerprint {
    pub fn matches_transcoded(&self, other: &Self) -> bool {
        if !self.is_consistent()
            || !other.is_consistent()
            || self.width != other.width
            || self.height != other.height
            || self.kind != other.kind
        {
            return false;
        }

        match self.frame_hashes.len().abs_diff(other.frame_hashes.len()) {
            0 => self
                .frame_hashes
                .iter()
                .zip(&other.frame_hashes)
                .all(|(left, right)| (left ^ right).count_ones() <= 6),
            1 if self.kind == MediaKind::Animated => {
                let (shorter, longer) = if self.frame_hashes.len() < other.frame_hashes.len() {
                    (&self.frame_hashes, &other.frame_hashes)
                } else {
                    (&other.frame_hashes, &self.frame_hashes)
                };
                (0..longer.len()).any(|skip_index| {
                    shorter.iter().enumerate().all(|(index, hash)| {
                        let longer_index = if index < skip_index { index } else { index + 1 };
                        (*hash ^ longer[longer_index]).count_ones() <= 6
                    })
                })
            }
            _ => false,
        }
    }

    pub fn is_consistent(&self) -> bool {
        self.width > 0
            && self.height > 0
            && self.frame_count == self.frame_hashes.len()
            && match self.kind {
                MediaKind::Static => self.frame_count == 1 && self.duration_ms == 0,
                MediaKind::Animated => self.frame_count >= 2,
            }
    }
}

#[derive(Debug, Error)]
pub enum FingerprintError {
    #[error("unsupported or corrupt media: {0}")]
    Decode(#[from] image::ImageError),
    #[error("failed to inspect media bytes: {0}")]
    Io(#[from] std::io::Error),
    #[error("media contains no decodable frame")]
    NoFrames,
}

fn visual_hash(image: &DynamicImage) -> u64 {
    let sample = image
        .resize_exact(8, 6, image::imageops::FilterType::Triangle)
        .to_rgba8();
    let gray = DynamicImage::ImageRgba8(sample.clone()).to_luma8();
    let average = gray.pixels().map(|pixel| u64::from(pixel[0])).sum::<u64>() / 48;
    let luminance_bits = gray
        .pixels()
        .enumerate()
        .fold(0_u64, |bits, (index, pixel)| {
            let bit = if u64::from(pixel[0]) >= average {
                1_u64
            } else {
                0_u64
            };
            bits | (bit << index)
        });
    let pixel_count = u64::from(sample.width()) * u64::from(sample.height());
    let (red, green, blue, alpha) =
        sample
            .pixels()
            .fold((0_u64, 0_u64, 0_u64, 0_u64), |sum, pixel| {
                (
                    sum.0 + u64::from(pixel[0]),
                    sum.1 + u64::from(pixel[1]),
                    sum.2 + u64::from(pixel[2]),
                    sum.3 + u64::from(pixel[3]),
                )
            });
    let quantize = |sum: u64| ((sum / pixel_count) >> 3) & 0x1f;
    let color_bits = quantize(red)
        | (quantize(green) << 5)
        | (quantize(blue) << 10)
        | (u64::from(alpha / pixel_count < 250) << 15);
    luminance_bits | (color_bits << 48)
}

fn format_name(format: ImageFormat) -> String {
    format
        .extensions_str()
        .first()
        .copied()
        .unwrap_or("unknown")
        .to_owned()
}

pub fn fingerprint_bytes(bytes: &[u8]) -> Result<MediaFingerprint, FingerprintError> {
    let sha256 = hex::encode(Sha256::digest(bytes));
    let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let format = reader.format().ok_or(FingerprintError::NoFrames)?;

    if format == ImageFormat::Gif {
        let frames = image::codecs::gif::GifDecoder::new(BufReader::new(Cursor::new(bytes)))?
            .into_frames()
            .collect_frames()?;
        return fingerprint_frames(sha256, format, frames);
    }

    if format == ImageFormat::WebP {
        let decoder = image::codecs::webp::WebPDecoder::new(BufReader::new(Cursor::new(bytes)))?;
        if decoder.has_animation() {
            return fingerprint_frames(sha256, format, decoder.into_frames().collect_frames()?);
        }
    }

    let decoded = reader.decode()?;
    let (width, height) = decoded.dimensions();
    Ok(MediaFingerprint {
        sha256,
        format: format_name(format),
        width,
        height,
        kind: MediaKind::Static,
        frame_count: 1,
        duration_ms: 0,
        frame_hashes: vec![visual_hash(&decoded)],
    })
}

fn fingerprint_frames(
    sha256: String,
    format: ImageFormat,
    frames: Vec<image::Frame>,
) -> Result<MediaFingerprint, FingerprintError> {
    let first = frames.first().ok_or(FingerprintError::NoFrames)?;
    let (width, height) = first.buffer().dimensions();
    let kind = if frames.len() > 1 {
        MediaKind::Animated
    } else {
        MediaKind::Static
    };
    let duration_ms = if kind == MediaKind::Animated {
        frames
            .iter()
            .map(|frame| {
                let (numerator, denominator) = frame.delay().numer_denom_ms();
                u64::from(numerator) / u64::from(denominator.max(1))
            })
            .sum()
    } else {
        0
    };
    let frame_hashes = frames
        .iter()
        .map(|frame| visual_hash(&DynamicImage::ImageRgba8(frame.buffer().clone())))
        .collect();
    Ok(MediaFingerprint {
        sha256,
        format: format_name(format),
        width,
        height,
        kind,
        frame_count: frames.len(),
        duration_ms,
        frame_hashes,
    })
}
