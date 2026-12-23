//! Bounded image thumbnail decoding for inline previews.
//!
//! Decoding untrusted images is a DoS vector: a small file can claim huge
//! dimensions. We cap the encoded size, the decoded pixel count, and the
//! output thumbnail size.

use image::ImageReader;
use std::io::Cursor;

/// Limits for image decoding.
#[derive(Clone, Copy, Debug)]
pub struct ImageLimits {
    /// Maximum encoded image size in bytes.
    pub max_bytes: usize,
    /// Maximum decoded pixels (width * height).
    pub max_pixels: u64,
    /// Longest side of the produced thumbnail.
    pub thumb_max: u32,
}

impl Default for ImageLimits {
    fn default() -> Self {
        Self {
            max_bytes: 25 * 1024 * 1024,
            max_pixels: 40_000_000,
            thumb_max: 512,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ImageError {
    #[error("image is {0} bytes, over the {1} byte limit")]
    TooLarge(usize, usize),
    #[error("image is {0} pixels, over the {1} pixel limit")]
    TooManyPixels(u64, u64),
    #[error("image could not be decoded: {0}")]
    Decode(String),
}

/// A decoded RGBA thumbnail.
pub struct Thumbnail {
    pub width: u32,
    pub height: u32,
    /// RGBA8, row-major, `width * height * 4` bytes.
    pub rgba: Vec<u8>,
}

impl Thumbnail {
    /// Width and height of the source image before thumbnail scaling.
    pub fn byte_len(&self) -> usize {
        self.rgba.len()
    }
}

/// Decodes `bytes` into an RGBA thumbnail, enforcing `limits`.
pub fn thumbnail(bytes: &[u8], limits: &ImageLimits) -> Result<Thumbnail, ImageError> {
    if bytes.len() > limits.max_bytes {
        return Err(ImageError::TooLarge(bytes.len(), limits.max_bytes));
    }
    let reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| ImageError::Decode(e.to_string()))?;

    // Check dimensions from the header before allocating the full buffer.
    let (w, h) = match reader.into_dimensions() {
        Ok((w, h)) => (u64::from(w), u64::from(h)),
        Err(e) => return Err(ImageError::Decode(e.to_string())),
    };
    let pixels = w.saturating_mul(h);
    if pixels > limits.max_pixels {
        return Err(ImageError::TooManyPixels(pixels, limits.max_pixels));
    }

    let reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| ImageError::Decode(e.to_string()))?;
    let img = reader
        .decode()
        .map_err(|e| ImageError::Decode(e.to_string()))?;
    let thumb = img.thumbnail(limits.thumb_max, limits.thumb_max).to_rgba8();
    Ok(Thumbnail {
        width: thumb.width(),
        height: thumb.height(),
        rgba: thumb.into_raw(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, RgbaImage};
    use std::io::Cursor;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let img = RgbaImage::from_fn(w, h, |x, y| image::Rgba([x as u8, y as u8, 128, 255]));
        let mut buf = Vec::new();
        img.write_to(&mut Cursor::new(&mut buf), ImageFormat::Png)
            .unwrap();
        buf
    }

    #[test]
    fn decodes_and_scales() {
        let bytes = png(1024, 512);
        let t = thumbnail(&bytes, &ImageLimits::default()).unwrap();
        assert!(t.width <= 512 && t.height <= 512);
        assert_eq!(t.rgba.len(), (t.width * t.height * 4) as usize);
    }

    #[test]
    fn rejects_oversized_file() {
        let bytes = png(8, 8);
        let limits = ImageLimits {
            max_bytes: 10,
            ..Default::default()
        };
        assert!(matches!(
            thumbnail(&bytes, &limits),
            Err(ImageError::TooLarge(..))
        ));
    }

    #[test]
    fn rejects_too_many_pixels() {
        let bytes = png(300, 300);
        let limits = ImageLimits {
            max_pixels: 1000,
            ..Default::default()
        };
        assert!(matches!(
            thumbnail(&bytes, &limits),
            Err(ImageError::TooManyPixels(..))
        ));
    }

    #[test]
    fn rejects_garbage() {
        assert!(thumbnail(b"not an image at all", &ImageLimits::default()).is_err());
    }
}
