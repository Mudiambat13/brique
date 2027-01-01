//! Smaller copies of images for the library of BRIQUE, with
//! [image](https://docs.rs/image), which is written in Rust.

use std::io::Cursor;
use std::sync::{Mutex, PoisonError};

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::imageops::FilterType as Smooth;
use image::{DynamicImage, ExtendedColorType, ImageDecoder, ImageEncoder, ImageReader, Limits};

/// The name of a format, the width, the height and the bytes.
pub type Small = (&'static str, u32, u32, Vec<u8>);

/// Photos of the largest phones have 50 million points for most of what they take.
const MOST_POINTS: u64 = 64_000_000;
/// Out of 100. Nobody sees the difference on a photo.
const QUALITY: u8 = 80;

/// One at a time: a photo of the largest phones takes 400 MB until it is smaller.
static ONE: Mutex<()> = Mutex::new(());

fn problem(e: image::ImageError) -> String {
    format!("the image cannot be read: {e}")
}

/// The image `bytes` with at most `largest` points on each side, upright. `None` if
/// it is small enough already, and a copy would not be much lighter.
pub fn resize(bytes: &[u8], largest: u32) -> Result<Option<Small>, String> {
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(MOST_POINTS * 4);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(problem)?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > MOST_POINTS {
        return Err(format!("the image has more than {MOST_POINTS} points"));
    }
    let turned = decoder.orientation().map_err(problem)?;
    // that of a photo for printers says nothing about red, green and blue
    let printed = matches!(
        decoder.original_color_type(),
        ExtendedColorType::Cmyk8 | ExtendedColorType::Cmyk16
    );
    let colors = decoder.icc_profile().ok().flatten().filter(|_| !printed);
    let jpeg = bytes.starts_with(b"\xff\xd8");
    let png = bytes.starts_with(b"\x89PNG");
    let whole = DynamicImage::from_decoder(decoder).map_err(problem)?;
    let fits = width <= largest && height <= largest;
    let mut small = if fits {
        whole
    } else {
        // averages the points that become one
        whole.resize(largest, largest, Smooth::Triangle)
    };
    small.apply_orientation(turned);
    let (kind, out) = if small.color().has_alpha() && see_through(&small) {
        ("png", write_png(&small, colors)?)
    } else {
        let photo = write_jpeg(&small, colors.clone())?;
        // a drawing is lighter as a PNG, and stays sharp
        let drawing = if png {
            write_png(&small, colors)?
        } else {
            Vec::new()
        };
        if png && drawing.len() <= photo.len() {
            ("png", drawing)
        } else {
            ("jpeg", photo)
        }
    };
    if fits && (!jpeg || out.len() > bytes.len() / 4 * 3) {
        return Ok(None);
    }
    Ok(Some((kind, small.width(), small.height(), out)))
}

/// Many images could be seen through, but have no such point.
fn see_through(image: &DynamicImage) -> bool {
    image.to_rgba8().pixels().any(|p| p.0[3] != 255)
}

fn write_jpeg(image: &DynamicImage, colors: Option<Vec<u8>>) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut out, QUALITY);
    if let Some(colors) = colors {
        // without it the colors are only a little different
        let _ = encoder.set_icc_profile(colors);
    }
    let gray = !image.color().has_color();
    let plain = if gray {
        DynamicImage::ImageLuma8(image.to_luma8())
    } else {
        DynamicImage::ImageRgb8(image.to_rgb8())
    };
    plain.write_with_encoder(encoder).map_err(problem)?;
    Ok(out)
}

fn write_png(image: &DynamicImage, colors: Option<Vec<u8>>) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut encoder =
        PngEncoder::new_with_quality(&mut out, CompressionType::Default, FilterType::Adaptive);
    if let Some(colors) = colors {
        let _ = encoder.set_icc_profile(colors);
    }
    let plain = if image.color().has_alpha() {
        DynamicImage::ImageRgba8(image.to_rgba8())
    } else {
        DynamicImage::ImageRgb8(image.to_rgb8())
    };
    plain.write_with_encoder(encoder).map_err(problem)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    fn photo(width: u32, height: u32, alpha: u8) -> DynamicImage {
        let mut n = 1u32;
        DynamicImage::ImageRgba8(RgbaImage::from_fn(width, height, |x, y| {
            n = n.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let noise = (n >> 27) as u8;
            Rgba([(x / 4) as u8 ^ noise, (y / 4) as u8 ^ noise, 90, alpha])
        }))
    }

    fn sizes(small: &Option<Small>) -> Option<(&str, u32, u32)> {
        small.as_ref().map(|s| (s.0, s.1, s.2))
    }

    #[test]
    fn formats_and_sizes() {
        let jpeg = write_jpeg(&photo(640, 320, 255), None).unwrap();
        let small = resize(&jpeg, 160).unwrap();
        assert_eq!(sizes(&small), Some(("jpeg", 160, 80)));
        assert!(small.unwrap().3.len() * 4 < jpeg.len());
        // small enough
        assert_eq!(resize(&jpeg, 640).unwrap(), None);
        let clear = write_png(&photo(640, 320, 100), None).unwrap();
        assert_eq!(sizes(&resize(&clear, 160).unwrap()), Some(("png", 160, 80)));
        let solid = write_png(&photo(640, 320, 255), None).unwrap();
        assert_eq!(
            sizes(&resize(&solid, 160).unwrap()),
            Some(("jpeg", 160, 80))
        );
        let plain = DynamicImage::new_rgb8(640, 320);
        let drawing = write_png(&plain, None).unwrap();
        assert_eq!(
            sizes(&resize(&drawing, 160).unwrap()),
            Some(("png", 160, 80))
        );
        // never nothing, even for a line
        let line = write_png(&DynamicImage::new_rgb8(4000, 1), None).unwrap();
        assert_eq!(resize(&line, 100).unwrap().unwrap().2, 1);
    }

    #[test]
    fn broken_images() {
        let jpeg = write_jpeg(&photo(64, 32, 255), None).unwrap();
        let png = write_png(&photo(64, 32, 100), None).unwrap();
        for whole in [jpeg, png] {
            for i in 0..whole.len() {
                let _ = resize(&whole[..i], 16);
                let mut wrong = whole.clone();
                wrong[i] ^= 0x55;
                let _ = resize(&wrong, 16);
            }
        }
        assert!(resize(b"GIF89a", 16).is_err() && resize(b"", 16).is_err());
    }
}
