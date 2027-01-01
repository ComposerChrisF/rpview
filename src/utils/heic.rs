//! HEIC/HEIF decoding through Apple's ImageIO, so macOS only.
//!
//! rpview ships no HEVC decoder of its own: the operating system's decodes
//! the file, and Apple patches it.  Every `unsafe` call this needs is here.

use crate::error::{AppError, AppResult};
use image::{DynamicImage, RgbaImage};
use objc2::rc::autoreleasepool;
use objc2_core_foundation::{
    CFBoolean, CFData, CFDictionary, CFNumber, CFRetained, CFString, CFType, CGPoint, CGRect,
    CGSize,
};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImageAlphaInfo, kCGColorSpaceSRGB,
};
use objc2_image_io::{
    CGImageSource, kCGImagePropertyOrientation, kCGImagePropertyPixelHeight,
    kCGImagePropertyPixelWidth, kCGImageSourceCreateThumbnailFromImageAlways,
    kCGImageSourceCreateThumbnailWithTransform, kCGImageSourceThumbnailMaxPixelSize,
};
use std::path::Path;

/// The most pixels to decode: 1 GiB of RGBA, above any camera's 200 MP.  A
/// damaged or hostile header can claim far more than memory holds.
const MAX_PIXELS: u64 = 1 << 28;

/// The size of the image at `path` as shown, that is after any rotation,
/// read without decoding the pixels.
pub fn dimensions(path: &Path) -> AppResult<(u32, u32)> {
    let bytes = read(path)?;
    autoreleasepool(|_| {
        source(&bytes)
            .and_then(|source| upright_size(&source))
            .ok_or_else(|| load_error(path, "Failed to read HEIC dimensions"))
    })
}

/// Decode the image at `path`, upright and converted to sRGB.
pub fn decode(path: &Path) -> AppResult<DynamicImage> {
    let bytes = read(path)?;
    let (size, mut pixels) = autoreleasepool(|_| {
        let source = source(&bytes).ok_or_else(|| load_error(path, "Failed to read HEIC file"))?;
        let size = upright_size(&source)
            .ok_or_else(|| load_error(path, "Failed to read HEIC dimensions"))?;
        if u64::from(size.0) * u64::from(size.1) > MAX_PIXELS {
            return Err(load_error(path, "HEIC image is too large to decode"));
        }
        let pixels =
            draw(&source, size).ok_or_else(|| load_error(path, "Failed to decode HEIC image"))?;
        Ok((size, pixels))
    })?;

    // For a file cut short or damaged, ImageIO still returns an image and
    // reports no error, but draws nothing from it.  An intact image that is
    // transparent all over looks the same and is refused too.
    if pixels.iter().skip(3).step_by(4).all(|&alpha| alpha == 0) {
        return Err(load_error(
            path,
            "HEIC image has no readable pixels; the file may be damaged or incomplete",
        ));
    }

    unpremultiply(&mut pixels);
    RgbaImage::from_raw(size.0, size.1, pixels)
        .map(DynamicImage::ImageRgba8)
        .ok_or_else(|| load_error(path, "Failed to decode HEIC image"))
}

fn read(path: &Path) -> AppResult<Vec<u8>> {
    std::fs::read(path).map_err(|e| load_error(path, &format!("Failed to open image: {e}")))
}

fn load_error(path: &Path, message: &str) -> AppError {
    AppError::ImageLoadError(path.to_path_buf(), message.to_string())
}

fn source(bytes: &[u8]) -> Option<CFRetained<CGImageSource>> {
    let data = CFData::from_bytes(bytes);
    // SAFETY: no options are passed, and the source retains `data`.
    unsafe { CGImageSource::with_data(&data, None) }
}

/// The size of the primary image after its orientation is applied.
fn upright_size(source: &CGImageSource) -> Option<(u32, u32)> {
    // SAFETY: no options are passed.  ImageIO documents the properties as a
    // dictionary with string keys, and the cast leaves the values untyped.
    let properties = unsafe {
        let properties = source.properties_at_index(source.primary_image_index(), None)?;
        CFRetained::cast_unchecked::<CFDictionary<CFString, CFType>>(properties)
    };
    let number = |key: &CFString| properties.get(key)?.downcast::<CFNumber>().ok()?.as_i64();
    // SAFETY: these are constants exported by ImageIO.
    let (width, height, orientation) = unsafe {
        (
            number(kCGImagePropertyPixelWidth)?,
            number(kCGImagePropertyPixelHeight)?,
            number(kCGImagePropertyOrientation),
        )
    };
    let (width, height) = (u32::try_from(width).ok()?, u32::try_from(height).ok()?);
    // Orientations 5 to 8 are the ones turned on their side.
    Some(match orientation {
        Some(5..=8) => (height, width),
        _ => (width, height),
    })
}

/// Draw the primary image, upright, into `size` RGBA pixels of sRGB with
/// premultiplied alpha.
fn draw(source: &CGImageSource, size: (u32, u32)) -> Option<Vec<u8>> {
    let longest_side = CFNumber::new_i64(i64::from(size.0.max(size.1)));
    let yes: &CFType = CFBoolean::new(true).as_ref();
    // A "thumbnail" of the full size is how ImageIO applies the orientation.
    // SAFETY: the keys are ImageIO's own, each with the type it documents.
    let image = unsafe {
        let options = CFDictionary::<CFString, CFType>::from_slices(
            &[
                kCGImageSourceCreateThumbnailFromImageAlways,
                kCGImageSourceCreateThumbnailWithTransform,
                kCGImageSourceThumbnailMaxPixelSize,
            ],
            &[yes, yes, longest_side.as_ref()],
        );
        source.thumbnail_at_index(source.primary_image_index(), Some(options.as_opaque()))?
    };

    let (width, height) = (size.0 as usize, size.1 as usize);
    let mut pixels = vec![0u8; width * height * 4];
    // SAFETY: `pixels` holds `height` rows of `width * 4` bytes, as the
    // context is told, and outlives the context, which is dropped below.
    let context = unsafe {
        let srgb = CGColorSpace::with_name(Some(kCGColorSpaceSRGB))?;
        CGBitmapContextCreate(
            pixels.as_mut_ptr().cast(),
            width,
            height,
            8,
            width * 4,
            Some(&srgb),
            CGImageAlphaInfo::PremultipliedLast.0,
        )?
    };
    let bounds = CGRect::new(
        CGPoint::new(0.0, 0.0),
        CGSize::new(width as f64, height as f64),
    );
    CGContext::draw_image(Some(&context), bounds, Some(&image));
    drop(context);
    Some(pixels)
}

/// Undo the premultiplied alpha that a CoreGraphics bitmap requires.
fn unpremultiply(rgba: &mut [u8]) {
    for px in rgba.as_chunks_mut::<4>().0 {
        let alpha = u32::from(px[3]);
        if (1..255).contains(&alpha) {
            for channel in &mut px[..3] {
                *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const RED: [u8; 4] = [204, 51, 51, 255];
    const GREEN: [u8; 4] = [51, 204, 51, 255];
    const BLUE: [u8; 4] = [51, 51, 204, 255];
    const GRAY: [u8; 4] = [204, 204, 204, 255];

    /// The fixtures are 64 × 48 as stored: red and green quadrants above
    /// blue and gray ones.
    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/heic")
            .join(name)
    }

    /// Check the color at the middle of each quadrant, allowing for lossy
    /// compression: top left, top right, bottom left, bottom right.
    fn assert_quadrants(image: &DynamicImage, expected: [[u8; 4]; 4]) {
        let rgba = image.to_rgba8();
        let (w, h) = rgba.dimensions();
        let centers = [
            (w / 4, h / 4),
            (w * 3 / 4, h / 4),
            (w / 4, h * 3 / 4),
            (w * 3 / 4, h * 3 / 4),
        ];
        for ((x, y), want) in centers.into_iter().zip(expected) {
            let got = rgba.get_pixel(x, y).0;
            let close = got.iter().zip(want).all(|(&g, w)| g.abs_diff(w) <= 6);
            assert!(close, "at ({x}, {y}): got {got:?}, want about {want:?}");
        }
    }

    #[test]
    fn decodes_the_pixels_in_place() {
        let path = fixture("quadrants.heic");
        assert_eq!(dimensions(&path).unwrap(), (64, 48));
        let image = decode(&path).unwrap();
        assert_eq!((image.width(), image.height()), (64, 48));
        assert_quadrants(&image, [RED, GREEN, BLUE, GRAY]);
    }

    #[test]
    fn turns_a_rotated_photo_upright() {
        // Orientation 6, as a phone held upright writes: turn it clockwise.
        let path = fixture("rotated.heic");
        assert_eq!(dimensions(&path).unwrap(), (48, 64));
        let image = decode(&path).unwrap();
        assert_eq!((image.width(), image.height()), (48, 64));
        assert_quadrants(&image, [BLUE, RED, GRAY, GREEN]);
    }

    #[test]
    fn keeps_alpha_straight() {
        // The gray quadrant is half transparent; its color must not darken.
        let image = decode(&fixture("alpha.heic")).unwrap();
        assert_quadrants(&image, [RED, GREEN, BLUE, [204, 204, 204, 128]]);
    }

    #[test]
    fn reports_a_file_whose_pixels_are_damaged() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("damaged.heic");
        let mut bytes = std::fs::read(fixture("quadrants.heic")).unwrap();
        let mdat = bytes.windows(4).position(|w| w == b"mdat").unwrap();
        bytes[mdat + 4..].fill(0);
        std::fs::write(&path, bytes).unwrap();

        // The header still reads, so only the decode can notice.
        assert_eq!(dimensions(&path).unwrap(), (64, 48));
        let error = decode(&path).unwrap_err().to_string();
        assert!(error.contains("damaged or incomplete"), "got: {error}");
    }

    #[test]
    fn refuses_a_file_that_claims_too_many_pixels() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("huge.heic");
        let mut bytes = std::fs::read(fixture("quadrants.heic")).unwrap();
        // An `ispe` box holds its version and flags, then the width and height.
        let ispe = bytes.windows(4).position(|w| w == b"ispe").unwrap();
        bytes[ispe + 8..ispe + 12].copy_from_slice(&20_000u32.to_be_bytes());
        bytes[ispe + 12..ispe + 16].copy_from_slice(&20_000u32.to_be_bytes());
        std::fs::write(&path, bytes).unwrap();

        assert_eq!(dimensions(&path).unwrap(), (20_000, 20_000));
        let error = decode(&path).unwrap_err().to_string();
        assert!(error.contains("too large"), "got: {error}");
    }

    #[test]
    fn reports_a_file_that_is_not_an_image() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("text.heic");
        std::fs::write(&path, b"not an image").unwrap();
        assert!(dimensions(&path).is_err());
        assert!(decode(&path).is_err());
        assert!(decode(&dir.path().join("missing.heic")).is_err());
    }
}
