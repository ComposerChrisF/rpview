#![allow(clippy::collapsible_if)]

use super::debug_eprintln;
use crate::error::{AppError, AppResult};
use crate::utils::animation::AnimationData;
use image::DynamicImage;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;

use resvg::usvg;

/// Result of an async image load operation
#[derive(Clone)]
pub struct LoadedImageData {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub animation_data: Option<AnimationData>,
    /// Stable cache key for this image (`{path_fnv}_{mtime}`), or `None` if
    /// the image is uncacheable (path canonicalization or mtime read failed).
    pub image_key: Option<String>,
    /// First 3 animation frames (if animated), cached for immediate display
    pub initial_frame_paths: Vec<PathBuf>,
    /// Rasterized temp PNG path (for SVG files)
    pub rasterized_path: Option<PathBuf>,
    /// Parsed SVG tree for dynamic re-rendering at different zoom levels
    pub svg_tree: Option<Arc<usvg::Tree>>,
}

/// Message sent from the background loader thread
pub enum LoaderMessage {
    /// Image loaded successfully
    Success(LoadedImageData),
    /// Image loading failed
    Error(PathBuf, String),
    /// Image exceeds size limit (path, width, height, max_dimension)
    OversizedImage(PathBuf, u32, u32, u32),
}

/// Handle to a background image loading operation
pub struct LoaderHandle {
    receiver: Receiver<LoaderMessage>,
    cancel_flag: Arc<Mutex<bool>>,
}

impl LoaderHandle {
    /// Try to receive a result from the loader (non-blocking)
    pub fn try_recv(&self) -> Option<LoaderMessage> {
        self.receiver.try_recv().ok()
    }

    /// Cancel the loading operation
    pub fn cancel(&self) {
        if let Ok(mut flag) = self.cancel_flag.lock() {
            *flag = true;
        }
    }
}

/// Start loading an image in the background
/// Returns a handle that can be used to check for completion or cancel
///
/// If max_dimension is Some(n) and either width or height exceeds n,
/// returns OversizedImage instead of Success
pub fn load_image_async(
    path: PathBuf,
    max_dimension: Option<u32>,
    force_load: bool,
) -> LoaderHandle {
    let (tx, rx) = mpsc::channel();
    let cancel_flag = Arc::new(Mutex::new(false));
    let cancel_flag_clone = cancel_flag.clone();

    thread::spawn(move || {
        // Check cancellation before starting
        if is_cancelled(&cancel_flag_clone) {
            return;
        }

        // Load image dimensions first (fast)
        let (width, height) = match get_image_dimensions(&path) {
            Ok(dims) => dims,
            Err(e) => {
                let _ = tx.send(LoaderMessage::Error(path, e.to_string()));
                return;
            }
        };

        // Check cancellation after dimensions
        if is_cancelled(&cancel_flag_clone) {
            return;
        }

        // Check if image exceeds size limit (unless force_load is true)
        if !force_load {
            if let Some(max_dim) = max_dimension {
                if width > max_dim || height > max_dim {
                    let _ = tx.send(LoaderMessage::OversizedImage(path, width, height, max_dim));
                    return;
                }
            }
        }

        // Rasterize SVGs to temp PNGs (2x for Retina) and keep parsed tree for re-rendering
        let (rasterized_path, svg_tree) = if crate::utils::file_scanner::is_svg(&path) {
            match crate::utils::svg::parse_svg(&path) {
                Ok(tree) => match crate::utils::svg::rerasterize_svg_full(&tree, 2.0) {
                    Ok(temp_path) => (Some(temp_path), Some(Arc::new(tree))),
                    Err(e) => {
                        let _ = tx.send(LoaderMessage::Error(path, e));
                        return;
                    }
                },
                Err(e) => {
                    let _ = tx.send(LoaderMessage::Error(path, e.to_string()));
                    return;
                }
            }
        } else {
            (None, None)
        };

        // Check cancellation after SVG rasterization
        if is_cancelled(&cancel_flag_clone) {
            return;
        }

        // Try to load animation data if it's an animated image
        let animation_data = crate::utils::animation::load_animation(&path)
            .ok()
            .flatten();

        // Check cancellation after animation detection
        if is_cancelled(&cancel_flag_clone) {
            return;
        }

        // Compute the persistent cache key for this image (path + mtime).
        let image_key = crate::utils::frame_cache::image_key(&path);

        // Cache first 3 frames for animated images using the persistent
        // disk cache (or skip if no key — the image is transient).
        let mut initial_frame_paths = Vec::new();
        if let (Some(anim_data), Some(key)) = (&animation_data, &image_key) {
            let initial_cache_count = std::cmp::min(3, anim_data.frames.len());
            debug_eprintln!(
                "[ASYNC LOAD] Caching first {} frames...",
                initial_cache_count
            );

            for (i, frame) in anim_data
                .frames
                .iter()
                .enumerate()
                .take(initial_cache_count)
            {
                if is_cancelled(&cancel_flag_clone) {
                    return;
                }

                let dest = match crate::utils::frame_cache::raw_frame_path(key, i) {
                    Ok(p) => p,
                    Err(_e) => {
                        debug_eprintln!(
                            "[ASYNC LOAD ERROR] Failed to resolve cache path for frame {}: {}",
                            i,
                            _e
                        );
                        initial_frame_paths.push(PathBuf::new());
                        continue;
                    }
                };

                if dest.exists() {
                    debug_eprintln!("[ASYNC LOAD] Frame {} already cached on disk", i);
                    initial_frame_paths.push(dest);
                    continue;
                }

                match frame.image.save(&dest) {
                    Ok(_) => {
                        debug_eprintln!("[ASYNC LOAD] Cached frame {}", i);
                        initial_frame_paths.push(dest);
                    }
                    Err(_e) => {
                        debug_eprintln!("[ASYNC LOAD ERROR] Failed to cache frame {}: {}", i, _e);
                        initial_frame_paths.push(PathBuf::new());
                    }
                }
            }
        }

        // Check cancellation before sending result
        if is_cancelled(&cancel_flag_clone) {
            return;
        }

        // Send success message
        let _ = tx.send(LoaderMessage::Success(LoadedImageData {
            path,
            width,
            height,
            animation_data,
            image_key,
            initial_frame_paths,
            rasterized_path,
            svg_tree,
        }));
    });

    LoaderHandle {
        receiver: rx,
        cancel_flag,
    }
}

fn is_cancelled(flag: &Arc<Mutex<bool>>) -> bool {
    flag.lock().map(|f| *f).unwrap_or(false)
}

/// Load an image from a file path (synchronous)
pub fn load_image(path: &Path) -> AppResult<DynamicImage> {
    // Check if file exists
    if !path.exists() {
        return Err(AppError::FileNotFound(path.to_path_buf()));
    }

    #[cfg(target_os = "macos")]
    if crate::utils::file_scanner::is_heic(path) {
        return crate::utils::heic::decode(path);
    }

    let load_error = |e: &dyn std::fmt::Display| {
        AppError::ImageLoadError(path.to_path_buf(), format!("Failed to load image: {}", e))
    };

    // Pick the format as `get_image_dimensions` does: from the file's
    // leading bytes, and from the extension only when those say nothing (as
    // for a TGA, which has no signature).
    let reader = image::ImageReader::open(path)
        .and_then(|reader| reader.with_guessed_format())
        .map_err(|e| load_error(&e))?;
    let tga_header = if reader.format() == Some(image::ImageFormat::Tga) {
        Some(checked_tga_header(path)?)
    } else {
        None
    };
    let image = reader.decode().map_err(|e| load_error(&e))?;

    // The decoder reads a 32-bit TGA's fourth byte as alpha even when the
    // header declares no alpha bits, where that byte is only padding.  Game
    // screenshots often leave it at zero, which would show an empty window.
    if let Some(header) = tga_header
        && image.color().has_alpha()
        && !header.declares_alpha()
    {
        return Ok(DynamicImage::ImageRgb8(image.to_rgb8()));
    }
    Ok(image)
}

/// The 18-byte header of a TGA file, read apart from the `image` crate's
/// decoder for the two things that decoder does not get from it.
struct TgaHeader([u8; 18]);

impl TgaHeader {
    fn read(path: &Path) -> std::io::Result<Self> {
        use std::io::Read;

        let mut header = [0u8; 18];
        std::fs::File::open(path)?.read_exact(&mut header)?;
        Ok(Self(header))
    }

    /// Whether the header declares alpha bits per pixel: the low four bits
    /// of the image descriptor, its last byte.
    fn declares_alpha(&self) -> bool {
        self.0[17] & 0x0F != 0
    }

    /// Whether this is a true-color or grayscale file that also carries a
    /// palette whose entries are not the size of its pixels.  The format
    /// allows the unused palette, but `image` 0.25.9 takes the pixel layout
    /// from it, and then panics or returns scrambled pixels.  0.25.10 fixes
    /// that; `TODO.md` § Dependencies Held Back says why it is not taken.
    fn has_palette_the_decoder_mis_sizes(&self) -> bool {
        let [palette_present, image_type] = [self.0[1], self.0[2]];
        let [palette_entry_bits, pixel_bits] = [self.0[7], self.0[16]];
        let color_mapped = matches!(image_type, 1 | 9);
        !color_mapped && palette_present == 1 && palette_entry_bits != pixel_bits
    }
}

/// Read the header of the TGA at `path`, refusing a file that the decoder
/// would mis-size (see `TgaHeader::has_palette_the_decoder_mis_sizes`).
fn checked_tga_header(path: &Path) -> AppResult<TgaHeader> {
    let header = TgaHeader::read(path).map_err(|e| {
        AppError::ImageLoadError(
            path.to_path_buf(),
            format!("Failed to read TGA header: {}", e),
        )
    })?;
    if header.has_palette_the_decoder_mis_sizes() {
        return Err(AppError::ImageLoadError(
            path.to_path_buf(),
            "Unsupported TGA: it carries a palette whose depth differs from its pixels".to_string(),
        ));
    }
    Ok(header)
}

/// Get image dimensions without fully loading the image
pub fn get_image_dimensions(path: &Path) -> AppResult<(u32, u32)> {
    // SVG files need special handling — image::ImageReader can't read them
    if crate::utils::file_scanner::is_svg(path) {
        return crate::utils::svg::get_svg_dimensions(path);
    }

    #[cfg(target_os = "macos")]
    if crate::utils::file_scanner::is_heic(path) {
        return crate::utils::heic::dimensions(path);
    }

    let reader = image::ImageReader::open(path).map_err(|e| {
        AppError::ImageLoadError(path.to_path_buf(), format!("Failed to open image: {}", e))
    })?;

    let reader = reader.with_guessed_format().map_err(|e| {
        AppError::ImageLoadError(
            path.to_path_buf(),
            format!("Failed to guess image format: {}", e),
        )
    })?;

    if reader.format() == Some(image::ImageFormat::Tga) {
        checked_tga_header(path)?;
    }

    let dimensions = reader.into_dimensions().map_err(|e| {
        AppError::ImageLoadError(
            path.to_path_buf(),
            format!("Failed to read dimensions: {}", e),
        )
    })?;

    Ok(dimensions)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn test_load_nonexistent_image() {
        let path = PathBuf::from("nonexistent.png");
        let result = load_image(&path);
        assert!(result.is_err());
    }

    #[test]
    fn load_nonexistent_returns_file_not_found() {
        let path = PathBuf::from("/no_such_dir/missing.png");
        let result = load_image(&path);
        assert!(matches!(result, Err(AppError::FileNotFound(_))));
    }

    #[test]
    fn load_real_png_succeeds() {
        // Create a minimal valid PNG in a temp file
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("test.png");
        let img = image::DynamicImage::new_rgba8(2, 2);
        img.save(&path).unwrap();

        let loaded = load_image(&path).unwrap();
        assert_eq!(loaded.width(), 2);
        assert_eq!(loaded.height(), 2);
    }

    #[test]
    fn get_dimensions_for_real_png() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("dim_test.png");
        let img = image::DynamicImage::new_rgba8(37, 53);
        img.save(&path).unwrap();

        let (w, h) = get_image_dimensions(&path).unwrap();
        assert_eq!(w, 37);
        assert_eq!(h, 53);
    }

    /// Image descriptor byte: top-left origin, no alpha bits declared.
    const TGA_NO_ALPHA_BITS: u8 = 0x20;
    /// Image descriptor byte: top-left origin, 8 alpha bits declared.
    const TGA_8_ALPHA_BITS: u8 = 0x28;

    /// Write an uncompressed 32-bit TGA, one row of the given B G R X
    /// quadruples, with `descriptor` as its image descriptor byte.
    fn write_tga32(path: &Path, descriptor: u8, bgrx: &[u8]) {
        let width = (bgrx.len() / 4) as u16;
        let mut bytes = vec![0u8; 18];
        bytes[2] = 2; // uncompressed true-color
        bytes[12..14].copy_from_slice(&width.to_le_bytes());
        bytes[14..16].copy_from_slice(&1u16.to_le_bytes());
        bytes[16] = 32; // bits per pixel
        bytes[17] = descriptor;
        bytes.extend_from_slice(bgrx);
        std::fs::write(path, bytes).unwrap();
    }

    #[test]
    fn tga_loads_by_extension_in_either_case() {
        // TGA has no signature, so the format comes from the extension alone.
        let dir = tempfile::TempDir::new().unwrap();
        for name in ["shot.tga", "SHOT2.TGA"] {
            let path = dir.path().join(name);
            image::RgbImage::from_pixel(5, 3, image::Rgb([10, 20, 30]))
                .save_with_format(&path, image::ImageFormat::Tga)
                .unwrap();

            assert_eq!(get_image_dimensions(&path).unwrap(), (5, 3));
            let loaded = load_image(&path).unwrap().to_rgba8();
            assert_eq!(loaded.dimensions(), (5, 3));
            assert_eq!(loaded.get_pixel(4, 2).0, [10, 20, 30, 255]);
        }
    }

    #[test]
    fn tga_declaring_no_alpha_bits_loads_opaque() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("padding.tga");
        // The fourth byte is padding here, whatever it holds.
        write_tga32(&path, TGA_NO_ALPHA_BITS, &[30, 20, 10, 0, 60, 50, 40, 7]);

        let loaded = load_image(&path).unwrap();
        assert!(!loaded.color().has_alpha());
        let loaded = loaded.to_rgba8();
        assert_eq!(loaded.get_pixel(0, 0).0, [10, 20, 30, 255]);
        assert_eq!(loaded.get_pixel(1, 0).0, [40, 50, 60, 255]);
    }

    #[test]
    fn tga_declaring_alpha_bits_keeps_its_alpha() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("alpha.tga");
        write_tga32(&path, TGA_8_ALPHA_BITS, &[30, 20, 10, 0, 60, 50, 40, 128]);

        let loaded = load_image(&path).unwrap().to_rgba8();
        assert_eq!(loaded.get_pixel(0, 0).0, [10, 20, 30, 0]);
        assert_eq!(loaded.get_pixel(1, 0).0, [40, 50, 60, 128]);
    }

    #[test]
    fn tga_declaring_alpha_bits_stays_transparent_when_all_alpha_is_zero() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("transparent.tga");
        write_tga32(&path, TGA_8_ALPHA_BITS, &[30, 20, 10, 0, 60, 50, 40, 0]);

        let loaded = load_image(&path).unwrap().to_rgba8();
        assert_eq!(loaded.get_pixel(0, 0).0, [10, 20, 30, 0]);
        assert_eq!(loaded.get_pixel(1, 0).0, [40, 50, 60, 0]);
    }

    /// TGA image types.
    const TGA_COLOR_MAPPED: u8 = 1;
    const TGA_TRUE_COLOR: u8 = 2;
    const TGA_COLOR_MAPPED_RLE: u8 = 9;
    const TGA_TRUE_COLOR_RLE: u8 = 10;

    /// Write a 4x4 true-color TGA of `pixel_bits` per pixel that also
    /// carries an unused two-entry palette of `palette_entry_bits`.  The
    /// pixels are written uncompressed, whatever `image_type` says.
    fn write_true_color_tga_with_palette(
        path: &Path,
        image_type: u8,
        palette_entry_bits: u8,
        pixel_bits: u8,
    ) {
        let mut bytes = vec![0u8; 18];
        bytes[1] = 1; // a palette is present
        bytes[2] = image_type;
        bytes[5] = 2; // palette length (low byte)
        bytes[7] = palette_entry_bits;
        bytes[12] = 4; // width
        bytes[14] = 4; // height
        bytes[16] = pixel_bits;
        bytes[17] = TGA_NO_ALPHA_BITS;
        bytes.extend(std::iter::repeat_n(
            0u8,
            2 * usize::from(palette_entry_bits / 8),
        ));
        let pixel = &[30u8, 20, 10, 0][..usize::from(pixel_bits / 8)];
        bytes.extend_from_slice(&pixel.repeat(4 * 4));
        std::fs::write(path, bytes).unwrap();
    }

    #[test]
    fn true_color_tga_with_a_palette_of_another_depth_is_refused() {
        // `image` 0.25.9 panics decoding the narrow-palette files (pixels
        // wider than palette entries) and scrambles the wide-palette one.
        let dir = tempfile::TempDir::new().unwrap();
        for (name, image_type, palette_entry_bits, pixel_bits) in [
            ("narrow_palette.tga", TGA_TRUE_COLOR, 24, 32),
            ("narrow_palette_rle.tga", TGA_TRUE_COLOR_RLE, 24, 32),
            ("wide_palette.tga", TGA_TRUE_COLOR, 32, 24),
        ] {
            let path = dir.path().join(name);
            write_true_color_tga_with_palette(&path, image_type, palette_entry_bits, pixel_bits);

            assert!(matches!(
                get_image_dimensions(&path),
                Err(AppError::ImageLoadError(..))
            ));
            assert!(matches!(
                load_image(&path),
                Err(AppError::ImageLoadError(..))
            ));
        }
    }

    #[test]
    fn true_color_tga_with_a_palette_of_its_own_depth_loads() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("palette.tga");
        write_true_color_tga_with_palette(&path, TGA_TRUE_COLOR, 24, 24);

        assert_eq!(get_image_dimensions(&path).unwrap(), (4, 4));
        let loaded = load_image(&path).unwrap().to_rgba8();
        assert_eq!(loaded.dimensions(), (4, 4));
        assert_eq!(loaded.get_pixel(3, 3).0, [10, 20, 30, 255]);
    }

    #[test]
    fn color_mapped_tga_is_not_taken_for_one_with_an_unused_palette() {
        // Here the palette is the image, and its entries are rightly wider
        // than the one-byte indices.
        let dir = tempfile::TempDir::new().unwrap();
        // The two indices, plain and as one raw run-length packet.
        for (name, image_type, indices) in [
            ("indexed.tga", TGA_COLOR_MAPPED, &[1u8, 0][..]),
            ("indexed_rle.tga", TGA_COLOR_MAPPED_RLE, &[0x01, 1, 0][..]),
        ] {
            let path = dir.path().join(name);
            let mut bytes = vec![0u8; 18];
            bytes[1] = 1; // a palette is present
            bytes[2] = image_type;
            bytes[5] = 2; // palette length (low byte)
            bytes[7] = 24; // bits per palette entry
            bytes[12] = 2; // width
            bytes[14] = 1; // height
            bytes[16] = 8; // bits per index
            bytes[17] = TGA_NO_ALPHA_BITS;
            bytes.extend_from_slice(&[30, 20, 10, 60, 50, 40]); // two B G R entries
            bytes.extend_from_slice(indices);
            std::fs::write(&path, bytes).unwrap();

            assert_eq!(get_image_dimensions(&path).unwrap(), (2, 1));
            let loaded = load_image(&path).unwrap().to_rgba8();
            assert_eq!(loaded.get_pixel(0, 0).0, [40, 50, 60, 255]);
            assert_eq!(loaded.get_pixel(1, 0).0, [10, 20, 30, 255]);
        }
    }

    #[test]
    fn load_image_reads_a_png_named_tga_as_the_png_it_is() {
        // `get_image_dimensions` accepts such a file from its leading bytes,
        // so the decode that follows must as well.
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("really_a_png.tga");
        image::RgbaImage::from_pixel(3, 2, image::Rgba([10, 20, 30, 0]))
            .save_with_format(&path, image::ImageFormat::Png)
            .unwrap();

        assert_eq!(get_image_dimensions(&path).unwrap(), (3, 2));
        let loaded = load_image(&path).unwrap().to_rgba8();
        assert_eq!(loaded.dimensions(), (3, 2));
        assert_eq!(loaded.get_pixel(2, 1).0, [10, 20, 30, 0]);
    }

    #[test]
    fn get_dimensions_nonexistent_returns_error() {
        let result = get_image_dimensions(Path::new("/tmp/no_such_file_12345.png"));
        assert!(result.is_err());
    }

    #[test]
    fn cancel_flag_starts_false() {
        let flag = Arc::new(Mutex::new(false));
        assert!(!is_cancelled(&flag));
    }

    #[test]
    fn cancel_flag_becomes_true() {
        let flag = Arc::new(Mutex::new(false));
        *flag.lock().unwrap() = true;
        assert!(is_cancelled(&flag));
    }

    #[test]
    fn loader_handle_cancel_sets_flag() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("cancel_test.png");
        let img = image::DynamicImage::new_rgba8(1, 1);
        img.save(&path).unwrap();

        let handle = load_image_async(path, None, false);
        handle.cancel();
        // After cancel, the flag should be set (regardless of whether
        // the thread already finished)
        assert!(is_cancelled(&handle.cancel_flag));
    }

    #[test]
    fn async_load_sends_success_for_valid_image() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("async_test.png");
        let img = image::DynamicImage::new_rgba8(10, 10);
        img.save(&path).unwrap();

        let handle = load_image_async(path, None, false);
        // Wait for result (with timeout)
        let mut result = None;
        for _ in 0..100 {
            if let Some(msg) = handle.try_recv() {
                result = Some(msg);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(
            matches!(result, Some(LoaderMessage::Success(_))),
            "expected Success, got {:?}",
            result.as_ref().map(|m| match m {
                LoaderMessage::Success(_) => "Success",
                LoaderMessage::Error(_, _) => "Error",
                LoaderMessage::OversizedImage(_, _, _, _) => "OversizedImage",
            })
        );
    }

    #[test]
    fn async_load_sends_oversized_when_exceeds_limit() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("big.png");
        let img = image::DynamicImage::new_rgba8(500, 500);
        img.save(&path).unwrap();

        let max_dim = 100;
        let handle = load_image_async(path, Some(max_dim), false);
        let mut result = None;
        for _ in 0..100 {
            if let Some(msg) = handle.try_recv() {
                result = Some(msg);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(matches!(
            result,
            Some(LoaderMessage::OversizedImage(_, _, _, _))
        ));
    }

    #[test]
    fn async_load_force_ignores_size_limit() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("big_force.png");
        let img = image::DynamicImage::new_rgba8(500, 500);
        img.save(&path).unwrap();

        let max_dim = 100;
        let handle = load_image_async(path, Some(max_dim), true);
        let mut result = None;
        for _ in 0..100 {
            if let Some(msg) = handle.try_recv() {
                result = Some(msg);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(
            matches!(result, Some(LoaderMessage::Success(_))),
            "force_load should bypass size limit"
        );
    }

    #[test]
    fn async_load_error_for_nonexistent_file() {
        let handle = load_image_async(PathBuf::from("/no_such_file_12345.png"), None, false);
        let mut result = None;
        for _ in 0..100 {
            if let Some(msg) = handle.try_recv() {
                result = Some(msg);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(matches!(result, Some(LoaderMessage::Error(_, _))));
    }
}
