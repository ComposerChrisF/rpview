#![allow(clippy::collapsible_if)]

use crate::OpenFile;
use crate::components::animation_indicator::AnimationIndicator;
use crate::components::error_display::ErrorDisplay;
use crate::components::processing_indicator::ProcessingIndicator;
use crate::components::zoom_indicator::ZoomIndicator;
use crate::state::ImageState;
use crate::state::image_state::FilterSettings;
use crate::utils::animation::AnimationData;
use crate::utils::debug_eprintln;
use crate::utils::filters;
use crate::utils::image_loader;
use crate::utils::nearest;
use crate::utils::style::{Colors, Spacing, TextSize};
use crate::utils::svg::SvgRerasterRegion;
use crate::utils::zoom;
use gpui::*;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Instant;

/// Result type for SVG re-rasterization background tasks
type SvgRerasterResult = Result<(PathBuf, Option<SvgRerasterRegion>), String>;

/// A snapshot of a displayed image, stored by Cmd/Ctrl+3..9 and recalled
/// with the corresponding number key. Slots let the user A/B compare
/// arbitrary images or processing stages: 1 = raw, 2 = processed, 3..9 =
/// user-saved snapshots.
#[derive(Clone)]
pub(crate) struct SavedSlot {
    pub render: Arc<gpui::RenderImage>,
    pub width: u32,
    pub height: u32,
}

/// Payload an async render worker (the GPU pipeline) sends back on completion:
/// the rendered image plus its pixel dimensions (which may differ from the
/// source's when the user picked a non-1× resize factor), or what went wrong.
pub(crate) type RenderResult = Result<RenderOutput, String>;
pub(crate) type RenderOutput = (Arc<gpui::RenderImage>, (u32, u32));

/// Convert an RGBA image to a BGRA-ordered `RenderImage` suitable for GPUI.
fn rgba_to_bgra_render_image(rgba: &image::RgbaImage) -> Arc<gpui::RenderImage> {
    let mut bgra = rgba.clone();
    for px in bgra.pixels_mut() {
        let r = px[0];
        px[0] = px[2];
        px[2] = r;
    }
    let frame = image::Frame::new(bgra);
    Arc::new(gpui::RenderImage::new(smallvec::SmallVec::from_elem(
        frame, 1,
    )))
}

/// GPUI asset that decodes a file with rpview's own decoder, cached by path
/// like GPUI's own path loader.  It stands in for that loader on formats it
/// cannot identify (GPUI picks the decoder from the file's leading bytes, and
/// a TGA has no signature) or has no decoder for (HEIC).
enum DecodedImageAsset {}

impl Asset for DecodedImageAsset {
    type Source = PathBuf;
    type Output = Result<Arc<RenderImage>, ImageCacheError>;

    // An `async fn` would borrow `_cx`, and the trait wants a `'static` future.
    #[allow(clippy::manual_async_fn)]
    fn load(
        source: Self::Source,
        _cx: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        async move { decode_to_render_image(&source) }
    }
}

/// Decode the file at `path` into a BGRA `RenderImage` for GPUI.
fn decode_to_render_image(path: &Path) -> Result<Arc<RenderImage>, ImageCacheError> {
    let mut bgra = image_loader::load_image(path)
        .map_err(|e| ImageCacheError::Asset(e.to_string().into()))?
        .into_rgba8();
    for px in bgra.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    debug_eprintln!(
        "[DECODE] {} decoded for display: {}x{}",
        path.display(),
        bgra.width(),
        bgra.height()
    );
    Ok(Arc::new(RenderImage::new(smallvec::SmallVec::from_elem(
        image::Frame::new(bgra),
        1,
    ))))
}

/// Whether the file at `path` is displayed through `DecodedImageAsset`.
fn is_decoded_here(path: &Path) -> bool {
    use crate::utils::file_scanner::{is_heic, is_tga};
    is_tga(path) || is_heic(path)
}

/// The decoded file at `path`, or `None` while it is still being decoded.
fn use_decoded_image(
    path: &PathBuf,
    window: &mut Window,
    cx: &mut App,
) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
    window.use_asset::<AssetLogger<DecodedImageAsset>>(path, cx)
}

/// The pixels `file_image_source(path)` displays, or `None` while they are
/// still being decoded.  Only the window that asked first is redrawn once they
/// are.
fn use_displayed_file(
    path: &Path,
    window: &mut Window,
    cx: &mut App,
) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
    if is_decoded_here(path) {
        use_decoded_image(&path.to_path_buf(), window, cx)
    } else {
        window.use_asset::<ImgResourceLoader>(&path.to_path_buf().into(), cx)
    }
}

/// Drop a failed decode of the file at `path`, so that it is tried again: the
/// file may have been incomplete only because it was still being downloaded.
/// GPUI would otherwise keep the failure until rpview quits.
pub fn forget_failed_decode(path: &Path, cx: &mut App) {
    if !is_decoded_here(path) {
        return;
    }
    let path = path.to_path_buf();
    // GPUI cannot be asked what it holds without starting a decode, so one
    // started here is dropped too.
    let (decode, started_here) = cx.fetch_asset::<AssetLogger<DecodedImageAsset>>(&path);
    if started_here || matches!(decode.peek(), Some(Err(_))) {
        cx.remove_asset::<AssetLogger<DecodedImageAsset>>(&path);
    }
}

/// The GPUI image source that displays the file at `path`.
fn file_image_source(path: &Path) -> ImageSource {
    if is_decoded_here(path) {
        let path = path.to_path_buf();
        ImageSource::Custom(Arc::new(move |window, cx| {
            use_decoded_image(&path, window, cx)
        }))
    } else {
        ImageSource::from(path.to_path_buf())
    }
}

/// Effective display dimensions for `loaded` at `frame_idx` (when animated).
///
/// Selection priority:
/// 1. **GPU pipeline enabled + render present** → that render's size
///    (`resize_factor` may have shrunk it).
/// 2. **Animated** → the current frame's source dimensions.
/// 3. **Static (or fallback)** → file dimensions.
fn effective_image_size(
    loaded: &LoadedImage,
    gpu_pipeline_enabled: bool,
    frame_idx: Option<usize>,
) -> (u32, u32) {
    if gpu_pipeline_enabled
        && loaded.gpu_pipeline_render.is_some()
        && let Some(size) = loaded.gpu_pipeline_render_size
    {
        return size;
    }
    if let Some(idx) = frame_idx
        && let Some(ref anim) = loaded.animation_data
        && let Some(frame) = anim.frames.get(idx)
    {
        return (frame.image.width(), frame.image.height());
    }
    (loaded.width, loaded.height)
}

/// Which pixels a nearest-neighbor overlay was rendered from.  A rendered
/// buffer is named by its GPUI id; the raw source by path and frame.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum NearestSourceId {
    Render(gpui::ImageId),
    Raw { path: PathBuf, frame: Option<usize> },
}

/// What a nearest-neighbor overlay depends on besides pan: when any of it
/// changes, the overlay no longer matches the image and is rendered again.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NearestKey {
    pub source: NearestSourceId,
    pub display_size: (u32, u32),
    pub zoom: f32,
    pub scale_factor: f32,
}

/// The pixels on screen, borrowed from the viewer, for a nearest-neighbor
/// overlay.
enum NearestSource<'a> {
    Render(&'a Arc<gpui::RenderImage>),
    Raw {
        path: &'a PathBuf,
    },
    Frame {
        path: &'a PathBuf,
        index: usize,
        image: &'a image::DynamicImage,
    },
}

impl NearestSource<'_> {
    fn id(&self) -> NearestSourceId {
        match self {
            Self::Render(r) => NearestSourceId::Render(r.id),
            Self::Raw { path } => NearestSourceId::Raw {
                path: (*path).clone(),
                frame: None,
            },
            Self::Frame { path, index, .. } => NearestSourceId::Raw {
                path: (*path).clone(),
                frame: Some(*index),
            },
        }
    }
}

/// Whether `overlay` covers every part of the image visible in `view`.
fn nearest_covers(overlay: &NearestOverlay, view: &nearest::View) -> bool {
    let (ox, oy) = overlay.image_origin;
    let (ow, oh) = overlay.image_extent();
    let (pan_x, pan_y) = view.pan;
    let x0 = (-pan_x / view.zoom).max(0.0);
    let x1 = ((view.viewport.0 - pan_x) / view.zoom).min(view.display_size.0 as f32);
    let y0 = (-pan_y / view.zoom).max(0.0);
    let y1 = ((view.viewport.1 - pan_y) / view.zoom).min(view.display_size.1 as f32);
    // Drawing rounds the overlay to whole device pixels, which closes a gap
    // of less than half of one; the rest is margin for rounding errors.
    let slack = 0.25 / (view.zoom * view.scale_factor);
    x1 <= x0
        || y1 <= y0
        || (ox <= x0 + slack && ox + ow >= x1 - slack && oy <= y0 + slack && oy + oh >= y1 - slack)
}

/// Magnify the part of a `RenderImage` that `rect` of `view` shows.
fn magnify_render(
    render: &RenderImage,
    view: &nearest::View,
    rect: nearest::DeviceRect,
) -> Option<Vec<u8>> {
    let bytes = render.as_bytes(0)?;
    let size = render.size(0);
    let size = (size.width.0 as u32, size.height.0 as u32);
    Some(nearest::render(
        bytes,
        size,
        nearest::Layout::Bgra,
        view,
        rect,
    ))
}

/// A nearest-neighbor overlay ready to draw in place of the image.
pub(crate) struct NearestOverlay {
    pub key: NearestKey,
    pub render: Arc<gpui::RenderImage>,
    /// Top-left corner in display-image coordinates (before zoom), so the
    /// overlay moves with the image when it pans.
    pub image_origin: (f32, f32),
    /// Size in device pixels.
    pub device_size: (u32, u32),
}

impl NearestOverlay {
    /// The overlay's extent in display-image coordinates.
    fn image_extent(&self) -> (f32, f32) {
        let per_device = 1.0 / (self.key.scale_factor * self.key.zoom);
        (
            self.device_size.0 as f32 * per_device,
            self.device_size.1 as f32 * per_device,
        )
    }
}

/// In-flight unified-GPU-pipeline job.  The wgpu dispatch itself can't be
/// cancelled mid-flight, so `cancel` is a "should I install this result?"
/// flag — set when a newer request arrives, checked in `check_gpu_processing`
/// so the stale render gets dropped instead of briefly flashing on screen.
pub(crate) struct GpuJob {
    pub handle: std::sync::mpsc::Receiver<RenderResult>,
    pub cancel: Arc<std::sync::atomic::AtomicBool>,
    /// Params the worker was launched with — copied onto
    /// `LoadedImage.cached_gpu_pipeline_params` when the result is installed.
    pub params: crate::gpu::UnifiedParams,
    /// Animation frame index the worker is processing.  `None` for static
    /// images.  Used at install time to write the result into the correct
    /// `gpu_frame_renders` slot.
    pub frame_idx: Option<usize>,
}

impl GpuJob {
    pub fn request_cancel(&self) {
        self.cancel
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Loaded image data
///
/// # Animation Frame Caching Strategy
///
/// For animated images (GIF, WEBP), frames are cached progressively to balance
/// responsiveness and performance:
///
/// **Phase 1: Initial Load** (in `load_image()`)
/// - Cache first 3 frames immediately to disk (~100-200ms)
/// - Pre-allocate empty PathBuf slots for remaining frames
/// - Display frame 0 immediately (fast UI feedback)
///
/// **Phase 2: Playback** (in `App::render()`)
/// - Cache next 3 frames ahead while animation plays (look-ahead caching)
/// - Frames are ready by the time playback reaches them
/// - After first loop, all frames are cached (smooth playback)
///
/// **Phase 3: GPU Preloading** (in `ImageViewer::render()`)
/// - Render next frame invisibly off-screen with `opacity(0.0)`
/// - Forces GPUI to load frame into GPU memory before display
/// - Eliminates black flashing between frames
///
/// This 3-phase approach provides:
/// - Fast initial display (user sees image within 200ms)
/// - No black flashing (GPU preload)
/// - Smooth playback after first loop (all frames cached)
#[derive(Clone)]
pub struct LoadedImage {
    // --- Core image metadata ---
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,

    // --- Filter state ---
    /// Decoded RGBA source, cached in memory so the filter thread doesn't have to
    /// reload and re-decode from disk on every slider tick. Populated lazily on
    /// the first filter application.
    pub decoded_rgba8: Option<Arc<image::RgbaImage>>,
    /// In-memory filtered image (most-recent-filtered only). Handed directly to
    /// GPUI via `ImageSource::Render`, no temp file.
    pub filtered_render: Option<Arc<gpui::RenderImage>>,
    /// Filter settings used to produce `filtered_render` (for change detection).
    pub cached_filter_settings: Option<FilterSettings>,

    // --- GPU pipeline state ---
    /// Output of the unified GPU pixel-shader pipeline (PSP3 algorithm,
    /// LC + SBC + Vibrance + Hue in OKLab).  Takes priority over
    /// `filtered_render` when present.  Cleared on navigation, reset, or when
    /// every stage is disabled.  Save File pulls BGRA bytes back out via
    /// `RenderImage::as_bytes(0)`.
    pub gpu_pipeline_render: Option<Arc<gpui::RenderImage>>,
    /// Pixel dimensions of `gpu_pipeline_render` — differs from `width`/
    /// `height` when `UnifiedParams::resize_factor != 1.0`.
    pub gpu_pipeline_render_size: Option<(u32, u32)>,
    /// Params used to produce `gpu_pipeline_render` (for change detection).
    pub cached_gpu_pipeline_params: Option<crate::gpu::UnifiedParams>,
    /// Animation frame index `gpu_pipeline_render` was produced from.
    /// `None` for static images.  Combined with `cached_gpu_pipeline_params`
    /// to form the cache key — a frame change with unchanged params still
    /// counts as a cache miss so playback re-processes each new frame.
    pub cached_gpu_pipeline_frame_idx: Option<usize>,
    /// Per-frame GPU pipeline renders for animated images, indexed by frame
    /// number.  `None` at an index means that frame hasn't been processed
    /// (or the cache was just invalidated by a parameter change).  Empty
    /// vec for static images.  Revisiting an already-processed frame during
    /// looped playback is a cache hit and avoids the ~30–80 ms pipeline run.
    pub gpu_frame_renders: Vec<Option<RenderOutput>>,

    // --- Animation ---
    /// Animation data (if this is an animated image)
    pub animation_data: Option<AnimationData>,
    /// Cached paths for each animation frame (disk cache)
    /// Empty PathBuf means frame not yet cached (will be cached on-demand)
    pub frame_cache_paths: Vec<PathBuf>,
    /// Persistent cache key for this image (`{path_fnv}_{mtime}`), or `None`
    /// if the image is uncacheable. Used to look up raw and LC-processed
    /// frames in `~/Library/Caches/rpview/cache/`.
    pub image_key: Option<String>,

    // --- SVG rasterization ---
    /// Rasterized temp PNG path (for SVG files)
    pub rasterized_path: Option<PathBuf>,
    /// Parsed SVG tree for dynamic re-rendering at different zoom levels
    pub svg_tree: Option<Arc<resvg::usvg::Tree>>,
    /// Scale factor used for the initial SVG rasterization (typically 2.0)
    pub svg_base_scale: f32,
}

/// Component for viewing images
pub struct ImageViewer {
    // --- Image loading / errors ---
    /// Currently loaded image
    pub(crate) current_image: Option<LoadedImage>,
    /// Error message if image failed to load
    pub(crate) error_message: Option<String>,
    /// Path of the image that failed to load (for full path display)
    pub(crate) error_path: Option<PathBuf>,
    /// Path to directory with no images (for friendly notice, not an error)
    pub(crate) no_images_path: Option<PathBuf>,
    /// Oversized image warning: (path, width, height, max_dimension)
    pub(crate) oversized_image: Option<(PathBuf, u32, u32, u32)>,

    // --- Viewport / interaction state ---
    /// Focus handle for keyboard events
    pub(crate) focus_handle: FocusHandle,
    /// Current image state (zoom, pan, etc.)
    pub(crate) image_state: ImageState,
    /// Last known viewport size (for fit-to-window calculations)
    pub(crate) viewport_size: Option<Size<Pixels>>,
    // These fields are accessed from the binary crate (app_render.rs) but the lib crate
    // can't see that usage, so the compiler warns about dead code.
    /// Z key drag zoom state: outer Option = Z key held, inner Option = actively dragging
    /// Inner tuple: (last_mouse_x, last_mouse_y, zoom_center_x, zoom_center_y)
    #[allow(dead_code)]
    pub(crate) z_drag_state: Option<Option<(f32, f32, f32, f32)>>,
    /// Drag-to-pan state: None = not dragging, Some((last_x, last_y)) = actively dragging.
    /// Click-and-drag pans the image with 1:1 pixel movement (no modifier key needed).
    #[allow(dead_code)]
    pub(crate) drag_pan_state: Option<(f32, f32)>,
    /// Whether a drag-to-pan actually moved (avoids unnecessary state saves on plain clicks).
    #[allow(dead_code)]
    pub(crate) drag_pan_moved: bool,

    // --- Async image loading ---
    /// Paths to preload into GPU (for smooth navigation)
    /// These images are rendered invisibly to prime the GPU texture cache
    pub(crate) preload_paths: Vec<PathBuf>,
    /// Active async loading operation
    pub(crate) loading_handle: Option<image_loader::LoaderHandle>,
    /// Loading state indicator
    pub(crate) is_loading: bool,

    // --- Filter processing ---
    /// Filter processing state
    pub(crate) is_processing_filters: bool,
    /// Handle for async filter processing — returns the filtered image in memory.
    pub(crate) filter_processing_handle:
        Option<std::sync::mpsc::Receiver<Result<Arc<gpui::RenderImage>, String>>>,

    /// Session-wide toggle for the GPU-pipeline output.  Pressing `1`
    /// (DisableFilters) flips this off so the raw source shows; `2`
    /// (EnableFilters) flips it back on.  The cached `gpu_pipeline_render`
    /// is preserved across the toggle so re-enabling is instant.
    pub(crate) gpu_pipeline_enabled: bool,

    // --- GPU pipeline processing ---
    /// In-flight GPU-pipeline job (cancel flag, result channel, params).
    /// `None` when no worker thread is running.
    pub(crate) gpu_job: Option<GpuJob>,
    /// Params queued for a follow-on GPU run.  Populated when
    /// `update_gpu_pipeline` is called while a worker is already in flight —
    /// `check_gpu_processing` re-enters `update_gpu_pipeline` with these
    /// once the current job finishes, so latest-queued wins on slider spam
    /// without piling up worker threads.
    pub(crate) pending_gpu_params: Option<crate::gpu::UnifiedParams>,
    /// Why the last GPU run failed, until the app takes it to show the user.
    /// Dropped if the image or the settings change first.
    pub(crate) gpu_error: Option<String>,

    // --- Saved snapshots ---
    /// User-saved image snapshots: indices 0..6 correspond to keys 3..9.
    pub(crate) saved_slots: [Option<SavedSlot>; 7],
    /// Which saved slot is currently being displayed (3..9), or `None` for
    /// the normal display path (raw / filtered / LC).
    pub(crate) active_slot: Option<u8>,

    // --- SVG re-rasterization ---
    /// Active sharp re-raster path (replaces blurry base raster when zoomed in)
    pub(crate) svg_reraster_path: Option<PathBuf>,
    /// Region info if this is a viewport-only re-raster (None = full render)
    pub(crate) svg_reraster_region: Option<SvgRerasterRegion>,
    /// Zoom level the active re-raster was rendered at
    pub(crate) svg_reraster_scale: Option<f32>,

    /// Pending re-raster path (GPU preloading before swap)
    pub(crate) pending_svg_reraster_path: Option<PathBuf>,
    /// Pending region info
    pub(crate) pending_svg_reraster_region: Option<SvgRerasterRegion>,
    /// GPU preload frame counter for pending re-raster
    pub(crate) pending_svg_reraster_preload_frames: u32,

    /// Channel receiving completed re-raster results from background thread
    pub(crate) svg_reraster_handle: Option<mpsc::Receiver<SvgRerasterResult>>,
    /// Whether a re-raster is currently in progress on a background thread
    pub(crate) is_svg_rerastering: bool,
    /// Cancel flag for in-flight re-raster
    pub(crate) svg_reraster_cancel: Option<Arc<Mutex<bool>>>,

    /// Timestamp of last zoom/pan change (for debouncing re-raster triggers)
    pub(crate) last_zoom_pan_change: Option<Instant>,

    // --- Nearest-neighbor magnification (see utils::nearest) ---
    /// Drawn in place of a magnified image; covers its visible part.
    pub(crate) nearest_overlay: Option<NearestOverlay>,
    /// An overlay is wanted, but the file is still being decoded.
    pub(crate) nearest_waiting: bool,
    /// Device pixels per logical pixel, as of the last `update_nearest_overlay`.
    pub(crate) nearest_scale_factor: f32,
}

impl ImageViewer {
    pub fn new(focus_handle: FocusHandle) -> Self {
        Self {
            current_image: None,
            error_message: None,
            error_path: None,
            no_images_path: None,
            oversized_image: None,
            focus_handle,
            image_state: ImageState::new(),
            viewport_size: None,
            z_drag_state: None,
            drag_pan_state: None,
            drag_pan_moved: false,
            preload_paths: Vec::new(),
            loading_handle: None,
            is_loading: false,
            is_processing_filters: false,
            filter_processing_handle: None,
            gpu_pipeline_enabled: true,
            gpu_job: None,
            pending_gpu_params: None,
            gpu_error: None,
            saved_slots: Default::default(),
            active_slot: None,
            svg_reraster_path: None,
            svg_reraster_region: None,
            svg_reraster_scale: None,
            pending_svg_reraster_path: None,
            pending_svg_reraster_region: None,
            pending_svg_reraster_preload_frames: 0,
            svg_reraster_handle: None,
            is_svg_rerastering: false,
            svg_reraster_cancel: None,
            last_zoom_pan_change: None,
            nearest_overlay: None,
            nearest_waiting: false,
            nearest_scale_factor: 1.0,
        }
    }

    /// Set the image state, rescaling `zoom` to preserve the apparent
    /// on-screen size when the effective display dimensions differ from
    /// what they were at save time. Without this, restoring `zoom = 1.0`
    /// from a saved state captured against a 4× LC render would render
    /// the source image at 1:1 (visibly 4× too small) rather than at the
    /// 4× apparent size the user actually saw.
    pub fn set_image_state(&mut self, state: ImageState) {
        let saved_eff = state.saved_effective_size;
        self.image_state = state;
        let current_eff = self.display_dimensions();
        if let (Some(saved), Some(current)) = (saved_eff, current_eff)
            && saved != current
        {
            self.rescale_for_size_change(saved, current);
        }
    }

    /// Get the current image state, capturing the effective display
    /// dimensions so a future restore can rescale zoom if the displayed
    /// pixel grid has changed.
    pub fn get_image_state(&self) -> ImageState {
        let mut state = self.image_state.clone();
        state.saved_effective_size = self.display_dimensions();
        state
    }

    /// Calculate and set fit-to-window zoom for the current image
    pub fn fit_to_window(&mut self) {
        if let (Some((eff_w, eff_h)), Some(viewport)) =
            (self.display_dimensions(), self.viewport_size)
        {
            let viewport_width: f32 = viewport.width.into();
            let viewport_height: f32 = viewport.height.into();

            let fit_zoom =
                zoom::calculate_fit_to_window(eff_w, eff_h, viewport_width, viewport_height);

            // Calculate pan to center the image in the viewing area
            let zoomed_width = eff_w as f32 * fit_zoom;
            let zoomed_height = eff_h as f32 * fit_zoom;
            let pan_x = (viewport_width - zoomed_width) / 2.0;
            let pan_y = (viewport_height - zoomed_height) / 2.0;

            self.image_state.zoom = fit_zoom;
            self.image_state.is_fit_to_window = true;
            self.image_state.pan = (pan_x, pan_y);
        }
    }

    /// Update viewport size and recalculate fit-to-window if needed
    pub fn update_viewport_size(&mut self, size: Size<Pixels>) {
        if self.viewport_size != Some(size) {
            self.viewport_size = Some(size);

            // If we're in fit-to-window mode, recalculate
            if self.image_state.is_fit_to_window {
                self.fit_to_window();
            }
        }
    }

    /// Zoom in, keeping the center of the image at the same screen location
    pub fn zoom_in(&mut self, step: f32) {
        let old_zoom = self.image_state.zoom;
        let new_zoom = zoom::zoom_in(old_zoom, step);

        // Adjust pan to keep center of image at same screen location (if we have the data)
        if let (Some((eff_w, eff_h)), Some(viewport)) =
            (self.display_dimensions(), self.viewport_size)
        {
            self.adjust_pan_for_zoom(eff_w, eff_h, viewport, old_zoom, new_zoom);
        }

        self.image_state.zoom = new_zoom;
        self.image_state.is_fit_to_window = false;
    }

    /// Zoom out, keeping the center of the image at the same screen location
    pub fn zoom_out(&mut self, step: f32) {
        let old_zoom = self.image_state.zoom;
        let new_zoom = zoom::zoom_out(old_zoom, step);

        // Adjust pan to keep center of image at same screen location (if we have the data)
        if let (Some((eff_w, eff_h)), Some(viewport)) =
            (self.display_dimensions(), self.viewport_size)
        {
            self.adjust_pan_for_zoom(eff_w, eff_h, viewport, old_zoom, new_zoom);
        }

        self.image_state.zoom = new_zoom;
        self.image_state.is_fit_to_window = false;
    }

    /// Adjust pan so the image pixel at the viewport center stays at the viewport center after zoom.
    /// Same math as zoom_toward_point but anchored on the viewport center instead of cursor.
    fn adjust_pan_for_zoom(
        &mut self,
        _img_width: u32,
        _img_height: u32,
        viewport: Size<Pixels>,
        old_zoom: f32,
        new_zoom: f32,
    ) {
        let (pan_x, pan_y) = self.image_state.pan;
        let vp_center_x: f32 = f32::from(viewport.width) / 2.0;
        let vp_center_y: f32 = f32::from(viewport.height) / 2.0;

        // Find which image pixel is currently at the viewport center
        let pixel_x = (vp_center_x - pan_x) / old_zoom;
        let pixel_y = (vp_center_y - pan_y) / old_zoom;

        // Compute new pan so that same pixel remains at the viewport center
        let new_pan_x = vp_center_x - pixel_x * new_zoom;
        let new_pan_y = vp_center_y - pixel_y * new_zoom;

        // Apply pan constraints
        self.image_state.pan = self.constrain_pan(new_pan_x, new_pan_y);
    }

    /// React to the effective image-size changing beneath us — e.g. the LC
    /// dialog's resize factor switches the displayed pixels from
    /// 1000×1000 → 4000×4000, or the `1`/`2` A/B toggle flips between the
    /// original source and a scaled LC render. Goal: keep the apparent
    /// on-screen size and pan position of the image unchanged so the user
    /// can cleanly compare at the same zoom/pan.
    ///
    /// For fit-to-window mode: recomputing the fit naturally preserves both
    /// the apparent size (still fills the viewport) and the pan (still
    /// centered), so we just re-call `fit_to_window`.
    ///
    /// Otherwise: scale `zoom` inversely with the size ratio and leave `pan`
    /// alone. `apparent_width = width * zoom` stays constant, and because
    /// `pan` is the screen position of the image's top-left corner, it
    /// doesn't shift when only the pixel grid underneath resamples.
    pub(crate) fn rescale_for_size_change(&mut self, old_eff: (u32, u32), new_eff: (u32, u32)) {
        if old_eff == new_eff || new_eff.0 == 0 || old_eff.0 == 0 {
            return;
        }
        if self.image_state.is_fit_to_window {
            self.fit_to_window();
        } else {
            let scale = old_eff.0 as f32 / new_eff.0 as f32;
            self.image_state.zoom *= scale;
        }
    }

    /// Run `f` after snapshotting `display_dimensions()`, then rescale
    /// zoom/pan if the dimensions changed. Use this around any mutation
    /// that can shift the effective display size (frame transitions,
    /// LC enable/disable, slot recall, batch swap, per-frame LC arrival)
    /// so the visible content stays in place.
    pub(crate) fn with_size_aware_change<F: FnOnce(&mut Self)>(&mut self, f: F) {
        let old_eff = self.display_dimensions();
        f(self);
        let new_eff = self.display_dimensions();
        if let (Some(old), Some(new)) = (old_eff, new_eff)
            && old != new
        {
            self.rescale_for_size_change(old, new);
        }
    }

    /// Atomically change the current animation frame, rescaling zoom/pan
    /// if the new frame's effective display dimensions differ. Returns
    /// `true` if the frame index actually changed.
    pub fn set_current_frame(&mut self, new_frame: usize) -> bool {
        let Some(ref anim) = self.image_state.animation else {
            return false;
        };
        if anim.current_frame == new_frame || new_frame >= anim.frame_count {
            return false;
        }
        self.with_size_aware_change(|s| {
            if let Some(ref mut anim) = s.image_state.animation {
                anim.current_frame = new_frame;
            }
        });
        true
    }

    /// Toggle between fit-to-window (centered) and 100% zoom.
    /// When going to fit-to-window, the image is fully centered.
    /// When going to 100%, the viewport-center anchor point is preserved.
    pub fn reset_zoom(&mut self) {
        if let (Some((eff_w, eff_h)), Some(viewport)) =
            (self.display_dimensions(), self.viewport_size)
        {
            if self.image_state.is_fit_to_window {
                // Currently at fit-to-window → switch to 100% keeping viewport center stable
                let old_zoom = self.image_state.zoom;
                self.adjust_pan_for_zoom(eff_w, eff_h, viewport, old_zoom, 1.0);
                self.image_state.zoom = 1.0;
                self.image_state.is_fit_to_window = false;
            } else {
                // Any other zoom → switch to fit-to-window, fully centered
                self.fit_to_window();
            }
        }
    }

    /// Set zoom to 100% (actual size) with image centered
    pub fn set_one_hundred_percent(&mut self) {
        if let (Some((eff_w, eff_h)), Some(viewport)) =
            (self.display_dimensions(), self.viewport_size)
        {
            let viewport_width: f32 = viewport.width.into();
            let viewport_height: f32 = viewport.height.into();

            let zoomed_width = eff_w as f32;
            let zoomed_height = eff_h as f32;
            let pan_x = (viewport_width - zoomed_width) / 2.0;
            let pan_y = (viewport_height - zoomed_height) / 2.0;

            self.image_state.zoom = 1.0;
            self.image_state.pan = (pan_x, pan_y);
            self.image_state.is_fit_to_window = false;
        }
    }

    /// Toggle between fit-to-window (centered) and 100% (centered).
    /// Both states are fully centered — this is Cmd+0 / Ctrl+0.
    pub fn reset_zoom_and_pan(&mut self) {
        if self.image_state.is_fit_to_window {
            self.set_one_hundred_percent();
        } else {
            self.fit_to_window();
        }
    }

    /// Pan the image with constraints to prevent panning completely off-screen
    pub fn pan(&mut self, delta_x: f32, delta_y: f32) {
        let (pan_x, pan_y) = self.image_state.pan;
        let new_pan_x = pan_x + delta_x;
        let new_pan_y = pan_y + delta_y;
        self.image_state.pan = self.constrain_pan(new_pan_x, new_pan_y);
    }

    /// Constrain pan to prevent the image from going completely off-screen
    /// Ensures at least a small portion of the image remains visible
    fn constrain_pan(&self, pan_x: f32, pan_y: f32) -> (f32, f32) {
        if let (Some((eff_w, eff_h)), Some(viewport)) =
            (self.display_dimensions(), self.viewport_size)
        {
            let viewport_width: f32 = viewport.width.into();
            let viewport_height: f32 = viewport.height.into();

            let zoomed_width = eff_w as f32 * self.image_state.zoom;
            let zoomed_height = eff_h as f32 * self.image_state.zoom;

            // Define minimum visible portion (e.g., 50 pixels or 10% of image, whichever is smaller)
            let min_visible_x = (zoomed_width * 0.1).min(50.0);
            let min_visible_y = (zoomed_height * 0.1).min(50.0);

            // Calculate allowed pan range
            // Image can be panned right until only min_visible_x pixels show on the left
            let max_pan_x = viewport_width - min_visible_x;
            // Image can be panned left until only min_visible_x pixels show on the right
            let min_pan_x = -(zoomed_width - min_visible_x);

            // Image can be panned down until only min_visible_y pixels show on the top
            let max_pan_y = viewport_height - min_visible_y;
            // Image can be panned up until only min_visible_y pixels show on the bottom
            let min_pan_y = -(zoomed_height - min_visible_y);

            // Clamp pan values to allowed range
            let constrained_x = pan_x.max(min_pan_x).min(max_pan_x);
            let constrained_y = pan_y.max(min_pan_y).min(max_pan_y);

            (constrained_x, constrained_y)
        } else {
            // No image or viewport, return unconstrained values
            (pan_x, pan_y)
        }
    }

    /// Zoom toward a specific point (cursor position)
    /// cursor_x and cursor_y are in viewport coordinates (pixels from top-left of viewport)
    pub fn zoom_toward_point(&mut self, cursor_x: f32, cursor_y: f32, zoom_in: bool, step: f32) {
        if self.current_image.is_none() {
            return;
        }

        let old_zoom = self.image_state.zoom;
        let new_zoom = if zoom_in {
            zoom::zoom_in(old_zoom, step)
        } else {
            zoom::zoom_out(old_zoom, step)
        };

        // Calculate the cursor position in image coordinates (before zoom)
        let (pan_x, pan_y) = self.image_state.pan;
        let cursor_in_image_x = (cursor_x - pan_x) / old_zoom;
        let cursor_in_image_y = (cursor_y - pan_y) / old_zoom;

        // Calculate the new pan to keep the cursor at the same image location
        let new_pan_x = cursor_x - cursor_in_image_x * new_zoom;
        let new_pan_y = cursor_y - cursor_in_image_y * new_zoom;

        // Update zoom first, then constrain pan
        self.image_state.zoom = new_zoom;
        self.image_state.pan = self.constrain_pan(new_pan_x, new_pan_y);
        self.image_state.is_fit_to_window = false;
    }

    /// Load an image from a path (synchronous, legacy)
    ///
    /// For animated images (GIF, WEBP), this implements a progressive loading strategy:
    /// 1. Cache first 3 frames immediately for instant display
    /// 2. Pre-allocate slots for remaining frames
    /// 3. Remaining frames are cached on-demand during playback (see `cache_frame()`)
    ///
    /// This approach provides:
    /// - Fast initial display (~100-200ms instead of waiting for all frames)
    /// - Smooth playback after first loop (all frames cached)
    /// - No black flashing (GPU preloading in render)
    ///
    /// Note: This method is kept for testing but not used in production.
    /// Use `load_image_async()` instead for non-blocking loading.
    #[allow(dead_code)]
    pub fn load_image(&mut self, path: PathBuf) {
        // Get dimensions to validate the image can be loaded
        match image_loader::get_image_dimensions(&path) {
            Ok((width, height)) => {
                // Try to load animation data if it's an animated image
                let animation_data = crate::utils::animation::load_animation(&path)
                    .ok()
                    .flatten();

                // Compute the persistent cache key (path + mtime).
                let image_key = crate::utils::frame_cache::image_key(&path);

                // Cache first 3 frames immediately for instant display, rest will load in background
                let mut frame_cache_paths = Vec::new();
                if let (Some(anim_data), Some(key)) = (animation_data.as_ref(), image_key.as_ref())
                {
                    let initial_cache_count = std::cmp::min(3, anim_data.frames.len());
                    debug_eprintln!(
                        "[LOAD] Caching first {} frames for immediate display...",
                        initial_cache_count
                    );
                    for (i, frame) in anim_data
                        .frames
                        .iter()
                        .enumerate()
                        .take(initial_cache_count)
                    {
                        let dest = match crate::utils::frame_cache::raw_frame_path(key, i) {
                            Ok(p) => p,
                            Err(_e) => {
                                debug_eprintln!(
                                    "[ERROR] Failed to resolve cache path for frame {}: {}",
                                    i,
                                    _e
                                );
                                frame_cache_paths.push(PathBuf::new());
                                continue;
                            }
                        };
                        if dest.exists() {
                            debug_eprintln!("[LOAD] Frame {} already cached on disk", i);
                            frame_cache_paths.push(dest);
                            continue;
                        }
                        match frame.image.save(&dest) {
                            Ok(_) => {
                                debug_eprintln!("[LOAD] Cached frame {}", i);
                                frame_cache_paths.push(dest);
                            }
                            Err(_e) => {
                                debug_eprintln!("[ERROR] Failed to cache frame {}: {}", i, _e);
                                frame_cache_paths.push(PathBuf::new());
                            }
                        }
                    }

                    // Pre-allocate paths for remaining frames (will be filled on-demand)
                    for _ in initial_cache_count..anim_data.frames.len() {
                        frame_cache_paths.push(PathBuf::new());
                    }
                    debug_eprintln!(
                        "[LOAD] Initial caching complete: {}/{} frames ready",
                        initial_cache_count,
                        anim_data.frames.len()
                    );
                } else if let Some(ref anim_data) = animation_data {
                    // No image_key (uncacheable image) — pre-allocate empty slots only.
                    for _ in 0..anim_data.frames.len() {
                        frame_cache_paths.push(PathBuf::new());
                    }
                }

                // Initialize animation state if we have animation data
                if let Some(ref anim_data) = animation_data {
                    use crate::state::image_state::AnimationState;
                    let mut anim_state =
                        AnimationState::new(anim_data.frame_count, anim_data.frame_durations());
                    // First few frames are cached, rest will load on-demand
                    // Check if we have at least 2 frames cached (frame 0 and frame 1)
                    let cached_count = frame_cache_paths
                        .iter()
                        .filter(|p| !p.as_os_str().is_empty() && p.exists())
                        .count();
                    anim_state.next_frame_ready = cached_count >= 2;
                    self.image_state.animation = Some(anim_state);
                } else {
                    self.image_state.animation = None;
                }

                let frame_count = animation_data.as_ref().map(|a| a.frame_count).unwrap_or(0);
                self.current_image = Some(LoadedImage {
                    path: path.clone(),
                    width,
                    height,
                    decoded_rgba8: None,
                    filtered_render: None,
                    cached_filter_settings: None,
                    gpu_pipeline_render: None,
                    gpu_pipeline_render_size: None,
                    cached_gpu_pipeline_params: None,
                    cached_gpu_pipeline_frame_idx: None,
                    gpu_frame_renders: vec![None; frame_count],
                    animation_data,
                    frame_cache_paths,
                    image_key,
                    rasterized_path: None,
                    svg_tree: None,
                    svg_base_scale: 2.0,
                });
                self.error_message = None;
                self.error_path = None;
                self.no_images_path = None;

                // Fit to window on load (if viewport size is known)
                self.fit_to_window();
            }
            Err(e) => {
                self.current_image = None;
                self.error_message = Some(e.to_string());
                self.error_path = Some(path);
            }
        }
    }

    /// Start loading an image asynchronously in the background
    pub fn load_image_async(
        &mut self,
        path: PathBuf,
        max_dimension: Option<u32>,
        force_load: bool,
    ) {
        // Cancel any previous loading operation
        if let Some(handle) = self.loading_handle.take() {
            handle.cancel();
        }

        // Start new async load
        debug_eprintln!("[ASYNC] Starting async load for: {}", path.display());
        self.loading_handle = Some(image_loader::load_image_async(
            path,
            max_dimension,
            force_load,
        ));
        self.is_loading = true;

        // Clear previous image and errors
        self.current_image = None;
        self.error_message = None;
        self.error_path = None;
        self.no_images_path = None;
        self.gpu_error = None;

        // Clear SVG re-raster state from previous image
        self.clear_svg_reraster_state();
    }

    /// Check if async loading has completed and process the result
    /// Returns true if an image was loaded or an error occurred
    pub fn check_async_load(&mut self) -> bool {
        if let Some(handle) = &self.loading_handle {
            if let Some(msg) = handle.try_recv() {
                // Clear the handle since loading is complete
                self.loading_handle = None;
                self.is_loading = false;

                match msg {
                    image_loader::LoaderMessage::Success(mut data) => {
                        debug_eprintln!("[ASYNC] Load complete: {}", data.path.display());

                        // Prepare frame cache paths
                        let mut frame_cache_paths = std::mem::take(&mut data.initial_frame_paths);
                        if let Some(ref anim_data) = data.animation_data {
                            // Pre-allocate empty slots for remaining frames
                            while frame_cache_paths.len() < anim_data.frames.len() {
                                frame_cache_paths.push(PathBuf::new());
                            }
                        }

                        // Initialize animation state if we have animation data
                        if let Some(ref anim_data) = data.animation_data {
                            use crate::state::image_state::AnimationState;
                            let mut anim_state = AnimationState::new(
                                anim_data.frame_count,
                                anim_data.frame_durations(),
                            );
                            let cached_count = frame_cache_paths
                                .iter()
                                .filter(|p| !p.as_os_str().is_empty() && p.exists())
                                .count();
                            anim_state.next_frame_ready = cached_count >= 2;
                            self.image_state.animation = Some(anim_state);
                        } else {
                            self.image_state.animation = None;
                        }

                        let frame_count = data
                            .animation_data
                            .as_ref()
                            .map(|a| a.frame_count)
                            .unwrap_or(0);
                        self.current_image = Some(LoadedImage {
                            path: data.path,
                            width: data.width,
                            height: data.height,
                            decoded_rgba8: None,
                            filtered_render: None,
                            cached_filter_settings: None,
                            gpu_pipeline_render: None,
                            gpu_pipeline_render_size: None,
                            cached_gpu_pipeline_params: None,
                            cached_gpu_pipeline_frame_idx: None,
                            gpu_frame_renders: vec![None; frame_count],
                            animation_data: data.animation_data,
                            frame_cache_paths,
                            image_key: data.image_key,
                            rasterized_path: data.rasterized_path,
                            svg_tree: data.svg_tree,
                            svg_base_scale: 2.0,
                        });
                        self.error_message = None;
                        self.error_path = None;
                        self.no_images_path = None;
                        self.oversized_image = None;

                        // Fit to window on load
                        self.fit_to_window();

                        return true;
                    }
                    image_loader::LoaderMessage::Error(path, msg) => {
                        debug_eprintln!("[ASYNC] Load failed: {}: {}", path.display(), msg);
                        self.current_image = None;
                        self.error_message = Some(msg);
                        self.error_path = Some(path);
                        self.oversized_image = None;

                        return true;
                    }
                    image_loader::LoaderMessage::OversizedImage(path, width, height, max_dim) => {
                        debug_eprintln!(
                            "[ASYNC] Image oversized: {}×{} exceeds max {}",
                            width,
                            height,
                            max_dim
                        );
                        self.current_image = None;
                        self.error_message = None;
                        self.error_path = None;
                        self.no_images_path = None;
                        self.oversized_image = Some((path, width, height, max_dim));

                        return true;
                    }
                }
            }
        }

        false
    }

    /// Update filtered image cache if needed (async)
    pub fn update_filtered_cache(&mut self) {
        debug_eprintln!("[ImageViewer::update_filtered_cache] Called");

        // Filters not supported for SVG files (the image crate can't read SVGs)
        if let Some(ref loaded) = self.current_image {
            if crate::utils::file_scanner::is_svg(&loaded.path) {
                return;
            }
        }

        // Cancel any previous filter processing when starting new one
        if self.is_processing_filters {
            debug_eprintln!("[ImageViewer::update_filtered_cache] Canceling previous processing");
            self.filter_processing_handle = None;
            self.is_processing_filters = false;
        }

        let Some(loaded) = self.current_image.as_mut() else {
            return;
        };

        let filters = self.image_state.filters;
        let filters_enabled = self.image_state.filters_enabled;

        let is_noop = !filters_enabled
            || (filters.brightness.abs() < 0.001
                && filters.contrast.abs() < 0.001
                && (filters.gamma - 1.0).abs() < 0.001);

        let needs_update = if is_noop {
            loaded.filtered_render.is_some()
        } else {
            loaded.cached_filter_settings.as_ref() != Some(&filters)
        };

        debug_eprintln!(
            "[ImageViewer::update_filtered_cache] noop={}, needs_update={}",
            is_noop,
            needs_update
        );

        if !needs_update {
            self.is_processing_filters = false;
            return;
        }

        if is_noop {
            // Drop the filtered buffer; render will fall back to the original.
            loaded.filtered_render = None;
            loaded.cached_filter_settings = None;
            self.is_processing_filters = false;
            return;
        }

        // Lazily decode the source RGBA8 the first time we need to filter this image.
        // All subsequent slider ticks reuse the same decoded buffer — no disk I/O.
        if loaded.decoded_rgba8.is_none() {
            match image_loader::load_image(&loaded.path) {
                Ok(img) => {
                    loaded.decoded_rgba8 = Some(Arc::new(img.to_rgba8()));
                }
                Err(_e) => {
                    debug_eprintln!("[ImageViewer::update_filtered_cache] Decode failed: {}", _e);
                    return;
                }
            }
        }
        let Some(source) = loaded.decoded_rgba8.clone() else {
            debug_eprintln!("[BUG] decoded_rgba8 is None after successful load");
            return;
        };

        self.is_processing_filters = true;
        let (sender, receiver) = std::sync::mpsc::channel();
        self.filter_processing_handle = Some(receiver);

        rayon::spawn(move || {
            debug_eprintln!("[FILTER_THREAD] LUT pass starting");
            let bgra = filters::apply_filters_to_bgra(
                &source,
                filters.brightness,
                filters.contrast,
                filters.gamma,
            );
            let frame = image::Frame::new(bgra);
            let render_image = Arc::new(gpui::RenderImage::new(smallvec::SmallVec::from_elem(
                frame, 1,
            )));
            debug_eprintln!("[FILTER_THREAD] LUT pass complete");
            let _ = sender.send(Ok(render_image));
        });
    }

    /// Run the unified GPU pipeline (PSP3 algorithm: LC + SBC + Vibrance + Hue
    /// in OKLab) on the current static image and store the result for display.
    ///
    /// **Synchronous on the calling thread.**  For typical interactive use at
    /// `resize_factor` ≤ 0.5 on a discrete or unified GPU this completes in a
    /// few tens of milliseconds; at full resolution on a 24 MP image it can
    /// take ~50 ms including readback.  If that proves laggy on slider drags
    /// we'll move it to a background task.
    ///
    /// **Static images only.**  For animated images we currently process the
    /// frame's already-decoded RGBA on a per-call basis without per-frame
    /// caching — performance acceptable for stills, not optimal for scrubbing
    /// animations.  The CPU LC path remains the production tool for
    /// animations.
    ///
    /// On `params.is_identity()` (no stages enabled or every enabled stage
    /// at default), clears the cached GPU output and returns.
    pub fn update_gpu_pipeline(&mut self, params: crate::gpu::UnifiedParams) {
        self.gpu_error = None;

        // The GPU pipeline doesn't make sense for SVGs (rasterized at a
        // fixed scale and the source isn't a flat RGBA buffer).
        if let Some(ref loaded) = self.current_image
            && crate::utils::file_scanner::is_svg(&loaded.path)
        {
            return;
        }

        let Some(loaded) = self.current_image.as_mut() else {
            return;
        };

        // Resize always applies — even with every stage disabled, a
        // `resize_factor != 1.0` produces a resized BGRA buffer for display.
        // We only fully bail out (clearing any cached GPU output) when both
        // `is_identity()` and `resize_factor == 1.0` — i.e. genuinely "no
        // pipeline effect at all."
        let resize_active = (params.resize_factor - 1.0).abs() > 0.001;
        let no_effect = params.is_identity() && !resize_active;

        // Zoom rescale (so the image stays visually anchored across changes
        // in displayed pixel dimensions) is deferred to the install path:
        // `check_gpu_processing` wraps the install in `with_size_aware_change`,
        // and the `no_effect` clear path below does the same.  Doing it
        // eagerly here would double-rescale on `with_size_aware_change`.
        // Cost: while a worker runs, the visible image keeps its old apparent
        // size — the snap to the new resize factor happens on completion.
        // That's the right call: an in-flight resize-factor change shouldn't
        // visually glitch (image flashing 4× larger or smaller for ~50ms)
        // before snapping back.

        if no_effect {
            // Cancel any in-flight worker — its result would be installed
            // moments after we wiped the cache, then immediately overwritten
            // by the next user action.  Saves a flicker.
            if let Some(job) = self.gpu_job.take() {
                job.request_cancel();
            }
            self.pending_gpu_params = None;
            self.with_size_aware_change(|s| {
                if let Some(loaded) = s.current_image.as_mut() {
                    loaded.gpu_pipeline_render = None;
                    loaded.gpu_pipeline_render_size = None;
                    loaded.cached_gpu_pipeline_params = None;
                    loaded.cached_gpu_pipeline_frame_idx = None;
                    loaded.gpu_frame_renders.iter_mut().for_each(|s| *s = None);
                }
            });
            return;
        }

        // Frame-aware cache key: for animated images, processing depends on
        // both the params AND the currently displayed frame.  Static images
        // have `frame_idx == None`, which trivially matches across calls.
        let frame_idx = self.image_state.animation.as_ref().map(|a| a.current_frame);

        // Parameter change invalidates every cached per-frame render — a
        // revisit must re-process under the new params, not install a stale
        // result from the previous param set.
        let params_changed = loaded.cached_gpu_pipeline_params.as_ref() != Some(&params);
        if params_changed {
            loaded.gpu_frame_renders.iter_mut().for_each(|s| *s = None);
        }

        // Currently-displayed render already matches?
        if !params_changed
            && loaded.cached_gpu_pipeline_frame_idx == frame_idx
            && loaded.gpu_pipeline_render.is_some()
        {
            return;
        }

        // Per-frame cache hit on a previously-processed frame (animated
        // playback's second loop, or scrubbing back to an earlier frame).
        // Install the cached render directly — no GPU work.  Wrapped in
        // `with_size_aware_change` because animated images can have
        // variable per-frame dimensions (GIFs especially).
        if let Some(idx) = frame_idx
            && !params_changed
            && idx < loaded.gpu_frame_renders.len()
            && let Some((render, size)) = loaded.gpu_frame_renders[idx].clone()
        {
            self.with_size_aware_change(|s| {
                if let Some(loaded) = s.current_image.as_mut() {
                    loaded.gpu_pipeline_render = Some(render);
                    loaded.gpu_pipeline_render_size = Some(size);
                    loaded.cached_gpu_pipeline_frame_idx = Some(idx);
                }
            });
            return;
        }

        // Worker already busy?  Stash these params and let `check_gpu_processing`
        // pick them up when the current job exits.  Cancel signal tells the
        // result handler to drop the in-flight result instead of flashing it
        // on screen (a stale render briefly visible before the new one
        // installs).  At most one worker is ever in flight.
        if let Some(job) = self.gpu_job.as_ref() {
            job.request_cancel();
            self.pending_gpu_params = Some(params);
            return;
        }

        // Lazily decode source RGBA (shared with CPU filter / LC paths).
        if loaded.decoded_rgba8.is_none() {
            match image_loader::load_image(&loaded.path) {
                Ok(img) => {
                    loaded.decoded_rgba8 = Some(Arc::new(img.to_rgba8()));
                }
                Err(e) => {
                    self.fail_gpu_pipeline(format!("could not read the image: {e}"));
                    return;
                }
            }
        }

        // For animated images, prefer the currently-displayed frame's
        // already-decoded RGBA (held in animation_data) over the on-disk
        // re-decode of frame 0.
        let (rgba, w, h): (Vec<u8>, u32, u32) = if let Some(ref anim_data) = loaded.animation_data {
            let idx = frame_idx
                .unwrap_or(0)
                .min(anim_data.frames.len().saturating_sub(1));
            let frame_rgba = anim_data.frames[idx].image.to_rgba8();
            let dims = frame_rgba.dimensions();
            (frame_rgba.into_raw(), dims.0, dims.1)
        } else {
            let Some(ref decoded) = loaded.decoded_rgba8 else {
                return;
            };
            let dims = decoded.dimensions();
            (decoded.as_raw().clone(), dims.0, dims.1)
        };

        self.spawn_gpu_worker(rgba, w, h, params, frame_idx);
    }

    /// Spawn a worker thread that runs `crate::gpu::process_pipeline` and
    /// sends the resulting `RenderImage` back via mpsc.  Precondition:
    /// `self.gpu_job` is `None`.  The worker constructs the `RenderImage`
    /// itself (gpui's `RenderImage` is `Send`) so the main thread only does
    /// O(1) work on completion — pulling the Arc out and stashing it.
    fn spawn_gpu_worker(
        &mut self,
        rgba: Vec<u8>,
        w: u32,
        h: u32,
        params: crate::gpu::UnifiedParams,
        frame_idx: Option<usize>,
    ) {
        use std::sync::atomic::AtomicBool;
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel();
        let params_for_thread = params.clone();
        self.gpu_job = Some(GpuJob {
            handle: rx,
            cancel,
            params,
            frame_idx,
        });

        rayon::spawn(move || {
            debug_eprintln!("[GPU_THREAD] start (frame {:?}, {}x{})", frame_idx, w, h);
            let result: RenderResult =
                match crate::gpu::process_pipeline(&rgba, w, h, &params_for_thread) {
                    Ok((bgra_bytes, out_w, out_h)) => {
                        match image::RgbaImage::from_raw(out_w, out_h, bgra_bytes) {
                            Some(bgra_image) => {
                                let frame = image::Frame::new(bgra_image);
                                let render = Arc::new(gpui::RenderImage::new(
                                    smallvec::SmallVec::from_elem(frame, 1),
                                ));
                                Ok((render, (out_w, out_h)))
                            }
                            None => Err(format!(
                                "the result is not the size of a {out_w}×{out_h} px image"
                            )),
                        }
                    }
                    Err(e) => Err(e.to_string()),
                };
            debug_eprintln!("[GPU_THREAD] done, produced={}", result.is_ok());
            let _ = tx.send(result);
        });
    }

    /// `true` while a GPU worker thread is running.
    pub fn is_processing_gpu(&self) -> bool {
        self.gpu_job.is_some()
    }

    /// Drain a completed GPU pipeline result, install it on the current
    /// image, and kick off any queued follow-on request.  Returns `true`
    /// when a result was installed or the run failed (caller should
    /// `cx.notify()`).
    pub fn check_gpu_processing(&mut self) -> bool {
        let Some(job) = self.gpu_job.as_ref() else {
            return false;
        };
        let Ok(result) = job.handle.try_recv() else {
            return false;
        };
        let Some(completed_job) = self.gpu_job.take() else {
            return false;
        };

        // If a newer request came in while this worker was running, drop
        // the result instead of installing a now-stale render.  The
        // pending-params re-entry below kicks off the replacement.
        let cancelled = completed_job
            .cancel
            .load(std::sync::atomic::Ordering::Relaxed);

        let changed = match result {
            _ if cancelled => false,
            // The image was closed during the run.
            Err(_) if self.current_image.is_none() => false,
            Err(error) => {
                self.fail_gpu_pipeline(error);
                true
            }
            Ok((render, size)) => {
                self.with_size_aware_change(|s| {
                    if let Some(loaded) = s.current_image.as_mut() {
                        loaded.gpu_pipeline_render = Some(render.clone());
                        loaded.gpu_pipeline_render_size = Some(size);
                        loaded.cached_gpu_pipeline_params = Some(completed_job.params);
                        loaded.cached_gpu_pipeline_frame_idx = completed_job.frame_idx;
                        if let Some(idx) = completed_job.frame_idx
                            && idx < loaded.gpu_frame_renders.len()
                        {
                            loaded.gpu_frame_renders[idx] = Some((render, size));
                        }
                    }
                });
                true
            }
        };

        if let Some(pending) = self.pending_gpu_params.take() {
            self.update_gpu_pipeline(pending);
        }
        changed
    }

    /// Show the unprocessed image, because an earlier output does not match
    /// the current settings, and keep `error` for the app to report.
    fn fail_gpu_pipeline(&mut self, error: String) {
        self.with_size_aware_change(Self::reset_gpu_pipeline);
        self.gpu_error = Some(error);
    }

    /// Drop any cached GPU pipeline output.  Called on reset and failure.
    pub fn reset_gpu_pipeline(&mut self) {
        self.gpu_error = None;
        if let Some(loaded) = self.current_image.as_mut() {
            loaded.gpu_pipeline_render = None;
            loaded.gpu_pipeline_render_size = None;
            loaded.cached_gpu_pipeline_params = None;
            loaded.cached_gpu_pipeline_frame_idx = None;
            loaded.gpu_frame_renders.iter_mut().for_each(|s| *s = None);
        }
    }

    /// Toggle the GPU pipeline display flag, with zoom/pan rescaled so the
    /// visible content stays put across the size change (going from a
    /// resized GPU buffer back to native dimensions, or vice versa).
    pub fn set_gpu_pipeline_enabled(&mut self, enabled: bool) {
        if self.gpu_pipeline_enabled == enabled {
            return;
        }
        self.with_size_aware_change(|s| s.gpu_pipeline_enabled = enabled);
    }

    /// Store the currently displayed image to a save slot (`slot` is 3..=9).
    /// Captures whichever image source the render path would use: a recalled
    /// slot, LC output, filtered output, or the raw source.
    pub fn store_slot(&mut self, slot: u8) {
        let idx = (slot.saturating_sub(3)) as usize;
        if idx >= self.saved_slots.len() {
            return;
        }
        if let Some(slot_data) = self.capture_current_display() {
            self.saved_slots[idx] = Some(slot_data);
        }
    }

    /// Recall a saved slot (`slot` is 3..=9). If the slot is empty this is
    /// a no-op. If recalling the same slot that's already active, it's also
    /// a no-op. The zoom is rescaled so the apparent on-screen size and pan
    /// position stay the same, matching the 1/2 A/B toggle behaviour.
    pub fn recall_slot(&mut self, slot: u8) {
        let idx = (slot.saturating_sub(3)) as usize;
        if idx >= self.saved_slots.len() || self.saved_slots[idx].is_none() {
            return;
        }
        if self.active_slot == Some(slot) {
            return;
        }
        self.with_size_aware_change(|s| s.active_slot = Some(slot));
    }

    /// Exit slot-recall mode, returning to the normal display path.
    /// Called by the `1`/`2` key handlers.
    pub fn clear_active_slot(&mut self) {
        if self.active_slot.is_none() {
            return;
        }
        self.with_size_aware_change(|s| s.active_slot = None);
    }

    /// Effective display dimensions taking active slot and animation frame
    /// into account.
    pub(crate) fn display_dimensions(&self) -> Option<(u32, u32)> {
        if let Some(slot) = self.active_slot {
            let idx = (slot - 3) as usize;
            return self.saved_slots[idx].as_ref().map(|s| (s.width, s.height));
        }
        let frame_idx = self.image_state.animation.as_ref().map(|a| a.current_frame);
        self.current_image
            .as_ref()
            .map(|img| effective_image_size(img, self.gpu_pipeline_enabled, frame_idx))
    }

    /// Capture the currently visible image as a `SavedSlot`.  Mirrors the
    /// display priority used by the renderer (active slot → GPU pipeline →
    /// filtered → raw) so a slot store, or `Save File`, captures exactly
    /// what's on screen.  Returns `None` when there is no image to capture
    /// (e.g. empty directory).
    pub(crate) fn capture_current_display(&mut self) -> Option<SavedSlot> {
        // If a slot is being recalled, clone its data directly.
        if let Some(slot) = self.active_slot {
            let idx = (slot - 3) as usize;
            return self.saved_slots[idx].clone();
        }
        let loaded = self.current_image.as_mut()?;
        // GPU pipeline render takes top priority when enabled, then filtered,
        // then raw source.
        if self.gpu_pipeline_enabled
            && let Some(ref render) = loaded.gpu_pipeline_render
        {
            let (w, h) = loaded
                .gpu_pipeline_render_size
                .unwrap_or((loaded.width, loaded.height));
            return Some(SavedSlot {
                render: render.clone(),
                width: w,
                height: h,
            });
        }
        if let Some(ref render) = loaded.filtered_render {
            return Some(SavedSlot {
                render: render.clone(),
                width: loaded.width,
                height: loaded.height,
            });
        }
        // Raw source — need to create a BGRA RenderImage on the fly.
        if loaded.decoded_rgba8.is_none() {
            if let Ok(img) = image_loader::load_image(&loaded.path) {
                loaded.decoded_rgba8 = Some(Arc::new(img.to_rgba8()));
            }
        }
        let rgba = loaded.decoded_rgba8.as_ref()?;
        let render = rgba_to_bgra_render_image(rgba);
        Some(SavedSlot {
            render,
            width: loaded.width,
            height: loaded.height,
        })
    }

    /// Check for completed filter processing and install the resulting in-memory image.
    /// Returns true if a new filtered image was applied this tick (caller may want to notify).
    pub fn check_filter_processing(&mut self) -> bool {
        let Some(receiver) = &self.filter_processing_handle else {
            return false;
        };
        let Ok(result) = receiver.try_recv() else {
            return false;
        };
        self.is_processing_filters = false;
        self.filter_processing_handle = None;
        match result {
            Ok(render_image) => {
                if let Some(loaded) = self.current_image.as_mut() {
                    loaded.filtered_render = Some(render_image);
                    loaded.cached_filter_settings = Some(self.image_state.filters);
                }
                true
            }
            Err(_e) => {
                debug_eprintln!(
                    "[ImageViewer::check_filter_processing] Filter failed: {}",
                    _e
                );
                false
            }
        }
    }

    // --- Nearest-neighbor magnification (see utils::nearest) ---

    /// The current view, or `None` before the viewport is known.
    fn nearest_view(&self) -> Option<nearest::View> {
        let viewport = self.viewport_size?;
        Some(nearest::View {
            display_size: self.display_dimensions()?,
            zoom: self.image_state.zoom,
            pan: self.image_state.pan,
            viewport: (viewport.width.into(), viewport.height.into()),
            scale_factor: self.nearest_scale_factor,
        })
    }

    /// The pixels on screen, in the renderer's priority order (saved slot →
    /// GPU pipeline → filtered → raw).  `None` for an SVG, which is
    /// re-rasterized sharp instead, and while an animation plays.
    fn nearest_source(&self) -> Option<NearestSource<'_>> {
        if let Some(slot) = self.active_slot {
            let saved = self.saved_slots[(slot - 3) as usize].as_ref()?;
            return Some(NearestSource::Render(&saved.render));
        }
        let loaded = self.current_image.as_ref()?;
        if loaded.svg_tree.is_some() {
            return None;
        }
        let animation = self.image_state.animation.as_ref();
        if animation.is_some_and(|a| a.is_playing) {
            return None;
        }
        let gpu = loaded
            .gpu_pipeline_render
            .as_ref()
            .filter(|_| self.gpu_pipeline_enabled);
        if let Some(render) = gpu.or(loaded.filtered_render.as_ref()) {
            return Some(NearestSource::Render(render));
        }
        match animation {
            Some(a) => Some(NearestSource::Frame {
                path: &loaded.path,
                index: a.current_frame,
                image: &loaded
                    .animation_data
                    .as_ref()?
                    .frames
                    .get(a.current_frame)?
                    .image,
            }),
            None => Some(NearestSource::Raw { path: &loaded.path }),
        }
    }

    /// The overlay to draw this frame, if one matches what is on screen.
    pub(crate) fn nearest_overlay_to_draw(&self) -> Option<&NearestOverlay> {
        let overlay = self.nearest_overlay.as_ref()?;
        let view = self.nearest_view()?;
        let current = NearestKey {
            source: self.nearest_source()?.id(),
            display_size: view.display_size,
            zoom: view.zoom,
            scale_factor: view.scale_factor,
        };
        (overlay.key == current).then_some(overlay)
    }

    /// Swap the drawn overlay, freeing the old one's texture in GPUI's atlas
    /// (it is never evicted otherwise).
    fn replace_nearest_overlay(&mut self, new: Option<NearestOverlay>, window: &mut Window) {
        if let Some(old) = std::mem::replace(&mut self.nearest_overlay, new) {
            let _ = window.drop_image(old.render);
        }
    }

    /// Keep the nearest-neighbor overlay in step with the view.  Call once
    /// per frame, after anything that changes the view; `enabled` is the
    /// user's setting.  The overlay is rendered here, not in the background,
    /// so that the image is never drawn smoothed first and sharp later.
    pub fn update_nearest_overlay(&mut self, enabled: bool, window: &mut Window, cx: &mut App) {
        self.nearest_scale_factor = window.scale_factor();
        self.nearest_waiting = false;
        let wanted = self
            .nearest_view()
            .filter(|view| enabled && nearest::magnifies(view))
            .and_then(|view| Some((view, self.nearest_source()?)));
        let Some((view, source)) = wanted else {
            self.replace_nearest_overlay(None, window);
            return;
        };
        let key = NearestKey {
            source: source.id(),
            display_size: view.display_size,
            zoom: view.zoom,
            scale_factor: view.scale_factor,
        };
        if self
            .nearest_overlay
            .as_ref()
            .is_some_and(|o| o.key == key && nearest_covers(o, &view))
        {
            return;
        }

        let mut waiting = false;
        let overlay = nearest::plan_rect(&view, nearest::PAD_FRACTION).and_then(|rect| {
            let bgra = match source {
                NearestSource::Render(render) => magnify_render(render, &view, rect)?,
                NearestSource::Raw { path } => {
                    let file = use_displayed_file(path, window, cx);
                    waiting = file.is_none();
                    magnify_render(&*file?.ok()?, &view, rect)?
                }
                NearestSource::Frame { image, .. } => {
                    let rgba = image.to_rgba8();
                    let size = rgba.dimensions();
                    nearest::render(&rgba, size, nearest::Layout::Rgba, &view, rect)
                }
            };
            let buffer = image::RgbaImage::from_raw(rect.width, rect.height, bgra)?;
            Some(NearestOverlay {
                key,
                render: Arc::new(RenderImage::new(smallvec::SmallVec::from_elem(
                    image::Frame::new(buffer),
                    1,
                ))),
                image_origin: (
                    (rect.x as f32 / view.scale_factor - view.pan.0) / view.zoom,
                    (rect.y as f32 / view.scale_factor - view.pan.1) / view.zoom,
                ),
                device_size: (rect.width, rect.height),
            })
        });
        self.nearest_waiting = waiting;
        self.replace_nearest_overlay(overlay, window);
    }

    // --- SVG dynamic re-rasterization methods ---

    /// Notify that zoom or pan changed, starting the debounce timer for SVG re-rasters.
    pub fn notify_svg_zoom_pan_changed(&mut self) {
        if let Some(ref loaded) = self.current_image {
            if loaded.svg_tree.is_some() {
                self.last_zoom_pan_change = Some(Instant::now());
            }
        }
    }

    /// Check whether a new SVG re-raster should be triggered.
    /// Call from the render loop; returns true if a background render was spawned.
    pub fn check_svg_reraster_needed(&mut self) -> bool {
        use crate::utils::svg;

        // Must have a pending debounce timestamp
        let Some(changed_at) = self.last_zoom_pan_change else {
            return false;
        };

        // Debounce: wait at least 150ms since the last zoom/pan change
        if changed_at.elapsed().as_millis() < 150 {
            return false;
        }

        // Don't start a new render if one is already in flight
        if self.is_svg_rerastering {
            return false;
        }

        let Some(loaded) = &self.current_image else {
            return false;
        };

        let Some(tree) = &loaded.svg_tree else {
            return false;
        };

        let current_zoom = self.image_state.zoom;
        let base_scale = loaded.svg_base_scale;

        // If current zoom is at or below the base scale (with 10% tolerance), the
        // initial rasterization is sharp enough — no need to re-render.
        if current_zoom <= base_scale * 1.1 {
            // Clear any existing re-raster since we're zoomed out enough
            if let Some(ref path) = self.svg_reraster_path {
                let _ = std::fs::remove_file(path);
            }
            self.svg_reraster_path = None;
            self.svg_reraster_region = None;
            self.svg_reraster_scale = None;
            self.last_zoom_pan_change = None;
            return false;
        }

        // If we already have a re-raster at this scale, check if viewport is still covered
        if let Some(existing_scale) = self.svg_reraster_scale {
            let scale_ratio = current_zoom / existing_scale;
            if (scale_ratio - 1.0).abs() < 0.05 {
                // Same scale — check if viewport is within the padded region (viewport-only case)
                if let Some(ref region) = self.svg_reraster_region {
                    if let Some(viewport) = self.viewport_size {
                        let vp_w: f32 = viewport.width.into();
                        let vp_h: f32 = viewport.height.into();
                        let (pan_x, pan_y) = self.image_state.pan;

                        // Visible SVG-space rect
                        let vis_x = -pan_x / current_zoom;
                        let vis_y = -pan_y / current_zoom;
                        let vis_w = vp_w / current_zoom;
                        let vis_h = vp_h / current_zoom;

                        // Check if fully contained in rendered region
                        if vis_x >= region.svg_x
                            && vis_y >= region.svg_y
                            && vis_x + vis_w <= region.svg_x + region.svg_w
                            && vis_y + vis_h <= region.svg_y + region.svg_h
                        {
                            self.last_zoom_pan_change = None;
                            return false;
                        }
                    }
                } else {
                    // Full render at same scale — no need to re-render
                    self.last_zoom_pan_change = None;
                    return false;
                }
            }
        }

        // Cancel any in-flight re-raster
        if let Some(ref cancel) = self.svg_reraster_cancel {
            if let Ok(mut flag) = cancel.lock() {
                *flag = true;
            }
        }
        self.svg_reraster_handle = None;
        self.svg_reraster_cancel = None;

        // Determine full vs viewport-only strategy
        let svg_size = tree.size();
        let full_w = (svg_size.width() * current_zoom).ceil() as u64;
        let full_h = (svg_size.height() * current_zoom).ceil() as u64;
        let total_pixels = full_w * full_h;

        let tree_clone = Arc::clone(tree);
        let (tx, rx) = mpsc::channel();
        let cancel_flag = Arc::new(Mutex::new(false));
        let cancel_clone = cancel_flag.clone();

        if total_pixels <= svg::MAX_FULL_RERASTER_PIXELS {
            // Full re-raster
            let zoom = current_zoom;
            std::thread::spawn(move || {
                if cancel_clone.lock().map(|f| *f).unwrap_or(false) {
                    return;
                }
                let result = svg::rerasterize_svg_full(&tree_clone, zoom).map(|path| (path, None));
                let _ = tx.send(result);
            });
        } else {
            // Viewport-only re-raster
            let viewport = self.viewport_size;
            let (pan_x, pan_y) = self.image_state.pan;
            let zoom = current_zoom;

            std::thread::spawn(move || {
                if cancel_clone.lock().map(|f| *f).unwrap_or(false) {
                    return;
                }
                let vp = match viewport {
                    Some(v) => v,
                    None => return,
                };
                let vp_w: f32 = vp.width.into();
                let vp_h: f32 = vp.height.into();

                // Convert viewport to SVG-space coordinates
                let vis_x = -pan_x / zoom;
                let vis_y = -pan_y / zoom;
                let vis_w = vp_w / zoom;
                let vis_h = vp_h / zoom;

                let result = svg::rerasterize_svg_viewport(
                    &tree_clone,
                    (vis_x, vis_y, vis_w, vis_h),
                    svg::VIEWPORT_PADDING_FACTOR,
                    zoom,
                )
                .map(|(path, region)| (path, Some(region)));

                let _ = tx.send(result);
            });
        }

        self.svg_reraster_handle = Some(rx);
        self.is_svg_rerastering = true;
        self.svg_reraster_cancel = Some(cancel_flag);
        self.last_zoom_pan_change = None;

        true
    }

    /// Poll the background re-raster thread. Returns true if a result was received.
    pub fn check_svg_reraster_processing(&mut self) -> bool {
        if let Some(ref receiver) = self.svg_reraster_handle {
            if let Ok(result) = receiver.try_recv() {
                match result {
                    Ok((path, region)) => {
                        self.pending_svg_reraster_path = Some(path);
                        self.pending_svg_reraster_region = region;
                        debug_eprintln!("[SVG] Re-raster complete, pending GPU preload");
                    }
                    Err(_e) => {
                        debug_eprintln!("[SVG] Re-raster failed: {}", _e);
                    }
                }
                self.is_svg_rerastering = false;
                self.svg_reraster_handle = None;
                self.svg_reraster_cancel = None;
                return true;
            }
        }
        false
    }

    /// Swap the pending re-raster into the active slot after GPU preloading.
    pub fn apply_pending_svg_reraster(&mut self) {
        if let Some(pending_path) = self.pending_svg_reraster_path.take() {
            // Delete old re-raster temp file
            if let Some(ref old_path) = self.svg_reraster_path {
                let _ = std::fs::remove_file(old_path);
            }

            self.svg_reraster_path = Some(pending_path);
            self.svg_reraster_region = self.pending_svg_reraster_region.take();
            self.svg_reraster_scale = Some(self.image_state.zoom);
            self.pending_svg_reraster_preload_frames = 0;

            debug_eprintln!(
                "[SVG] Applied re-raster at zoom {:.2}",
                self.image_state.zoom
            );
        }
    }

    /// Clean up all SVG re-raster state (call on image change).
    pub fn clear_svg_reraster_state(&mut self) {
        // Cancel in-flight render
        if let Some(ref cancel) = self.svg_reraster_cancel {
            if let Ok(mut flag) = cancel.lock() {
                *flag = true;
            }
        }

        // Delete temp files
        if let Some(ref path) = self.svg_reraster_path {
            let _ = std::fs::remove_file(path);
        }
        if let Some(ref path) = self.pending_svg_reraster_path {
            let _ = std::fs::remove_file(path);
        }

        self.svg_reraster_path = None;
        self.svg_reraster_region = None;
        self.svg_reraster_scale = None;
        self.pending_svg_reraster_path = None;
        self.pending_svg_reraster_region = None;
        self.pending_svg_reraster_preload_frames = 0;
        self.svg_reraster_handle = None;
        self.is_svg_rerastering = false;
        self.svg_reraster_cancel = None;
        self.last_zoom_pan_change = None;
    }

    /// Clear the current image
    pub fn clear(&mut self) {
        self.current_image = None;
        self.error_message = None;
        self.error_path = None;
        self.no_images_path = None;
        self.gpu_error = None;
    }

    /// Cache a specific animation frame to disk if not already cached
    ///
    /// This is part of the progressive loading strategy for animations.
    /// Called from the render loop to cache frames 3+ ahead of playback.
    ///
    /// # Arguments
    /// * `frame_index` - The frame index to cache (0-based)
    ///
    /// # Returns
    /// * `true` if the frame is now cached (either was already cached or just cached)
    /// * `false` if caching failed or this is not an animated image
    ///
    /// # Performance
    /// Caching happens synchronously but is called during animation playback,
    /// so it happens while previous frames are being displayed (non-blocking UX).
    pub fn cache_frame(&mut self, frame_index: usize) -> bool {
        let Some(loaded) = self.current_image.as_mut() else {
            return false;
        };

        let Some(anim_data) = &loaded.animation_data else {
            return false;
        };

        // Check if frame is already cached
        if frame_index < loaded.frame_cache_paths.len() {
            let cached_path = &loaded.frame_cache_paths[frame_index];
            if !cached_path.as_os_str().is_empty() && cached_path.exists() {
                return true; // Already cached
            }
        }

        // Cache the frame to the persistent cache directory.
        let Some(key) = loaded.image_key.as_ref() else {
            return false; // Uncacheable image (no path/mtime).
        };
        if frame_index >= anim_data.frames.len() {
            return false;
        }

        let dest = match crate::utils::frame_cache::raw_frame_path(key, frame_index) {
            Ok(p) => p,
            Err(_e) => {
                debug_eprintln!(
                    "[ERROR] Failed to resolve cache path for frame {}: {}",
                    frame_index,
                    _e
                );
                return false;
            }
        };

        // If another path resolved to the same destination already, just record it.
        if dest.exists() {
            if frame_index < loaded.frame_cache_paths.len() {
                loaded.frame_cache_paths[frame_index] = dest;
            }
            return true;
        }

        match anim_data.frames[frame_index].image.save(&dest) {
            Ok(_) => {
                debug_eprintln!("[CACHE] Cached frame {} on-demand", frame_index);
                if frame_index < loaded.frame_cache_paths.len() {
                    loaded.frame_cache_paths[frame_index] = dest;
                }
                true
            }
            Err(_e) => {
                debug_eprintln!("[ERROR] Failed to cache frame {}: {}", frame_index, _e);
                false
            }
        }
    }
}

impl ImageViewer {
    /// Render the image viewer as an element (for inline rendering without cx.new())
    pub fn render_view<V: 'static>(
        &self,
        background_color: [u8; 3],
        overlay_transparency: u8,
        font_size_scale: f32,
        show_zoom_indicator: bool,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> impl IntoElement {
        if self.is_loading {
            // Show loading indicator
            use crate::components::loading_indicator::LoadingIndicator;
            let text_color = Colors::text_for_background(background_color);
            div()
                .size_full()
                .child(cx.new(|_cx| {
                    LoadingIndicator::new("Loading image...").with_text_color(text_color)
                }))
                .into_any_element()
        } else if let Some((ref path, width, height, max_dim)) = self.oversized_image {
            // Show oversized image warning with Load Anyway button
            use crate::utils::style::{Colors, Spacing, TextSize};

            let canonical_path = path
                .canonicalize()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|_| path.display().to_string());

            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgb(
                    ((background_color[0] as u32) << 16) |
                    ((background_color[1] as u32) << 8) |
                    (background_color[2] as u32)
                ))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(Spacing::lg())
                        .max_w(px(600.0))
                        .px(Spacing::xl())
                        .py(Spacing::xl())
                        .bg(rgba(0x50fa7b22))
                        .border_2()
                        .border_color(Colors::info())
                        .rounded(px(8.0))
                        .child(
                            div()
                                .text_size(TextSize::xl())
                                .text_color(Colors::info())
                                .font_weight(FontWeight::BOLD)
                                .child("⚠ Large Image Protection")
                        )
                        .child(
                            div()
                                .text_size(TextSize::md())
                                .text_color(Colors::text())
                                .text_align(gpui::TextAlign::Center)
                                .child(format!(
                                    "This image is {}×{} pixels, which exceeds the maximum dimension limit of {} pixels.",
                                    width, height, max_dim
                                ))
                        )
                        .child(
                            div()
                                .text_size(TextSize::sm())
                                .text_color(rgb(0xaaaaaa))
                                .text_align(gpui::TextAlign::Center)
                                .child("Loading very large images may cause slowdowns or high memory usage.")
                        )
                        .child(
                            div()
                                .text_size(TextSize::sm())
                                .text_color(rgb(0x888888))
                                .text_align(gpui::TextAlign::Center)
                                .px(Spacing::md())
                                .py(Spacing::xs())
                                .bg(rgb(0x2a2a2a))
                                .rounded(px(4.0))
                                .child(canonical_path)
                        )
                        .child(
                            div()
                                .text_size(TextSize::md())
                                .text_color(Colors::text())
                                .text_align(gpui::TextAlign::Center)
                                .mt(Spacing::md())
                                .child("To load this image:")
                        )
                        .child(
                            div()
                                .text_size(TextSize::sm())
                                .text_color(rgb(0xaaaaaa))
                                .text_align(gpui::TextAlign::Center)
                                .child("Open Settings (Cmd+,) > Performance > Maximum image dimension")
                        )
                        .child(
                            div()
                                .text_size(TextSize::sm())
                                .text_color(rgb(0xaaaaaa))
                                .text_align(gpui::TextAlign::Center)
                                .child(format!("and increase the limit above {} px", max_dim))
                        )
                )
                .into_any_element()
        } else if let Some(ref path) = self.no_images_path {
            // Show friendly notice when directory has no images (not an error)
            let display_path = path.display().to_string();
            let text_color = Colors::text_for_background(background_color);
            div()
                .size_full()
                .flex()
                .flex_col()
                .justify_center()
                .items_center()
                .gap(Spacing::lg())
                .child(
                    div()
                        .text_size(TextSize::xl())
                        .text_color(text_color)
                        .text_align(gpui::TextAlign::Center)
                        .child("The current directory does not contain any images."),
                )
                .child(
                    div()
                        .text_size(TextSize::xl())
                        .text_color(text_color)
                        .text_align(gpui::TextAlign::Center)
                        .child(display_path),
                )
                .child(
                    div()
                        .mt(Spacing::lg())
                        .px(Spacing::lg())
                        .py(Spacing::sm())
                        .bg(Colors::info())
                        .rounded(px(6.0))
                        .text_size(TextSize::md())
                        .text_color(rgb(0x1a1a1a))
                        .font_weight(FontWeight::MEDIUM)
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(0x6272a4)))
                        .on_mouse_down(MouseButton::Left, |_event, window, cx| {
                            window.dispatch_action(OpenFile.boxed_clone(), cx);
                        })
                        .child("Open Image"),
                )
                .into_any_element()
        } else if let Some(ref error) = self.error_message {
            // Show error message with full canonical path if available
            let full_message = if let Some(ref path) = self.error_path {
                let canonical_path = path
                    .canonicalize()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|_| path.display().to_string());
                format!("{}\n\nFull path: {}", error, canonical_path)
            } else {
                error.clone()
            };

            let text_color = Colors::text_for_background(background_color);
            div()
                .size_full()
                .child(cx.new(|_cx| ErrorDisplay::new(full_message).with_text_color(text_color)))
                .into_any_element()
        } else if let Some(ref loaded) = self.current_image {
            self.render_image(
                loaded,
                background_color,
                overlay_transparency,
                font_size_scale,
                show_zoom_indicator,
                window,
                cx,
            )
        } else {
            div().size_full().into_any_element()
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_image<V>(
        &self,
        loaded: &LoadedImage,
        background_color: [u8; 3],
        overlay_transparency: u8,
        font_size_scale: f32,
        show_zoom_indicator: bool,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> AnyElement {
        let (width, height) = self
            .display_dimensions()
            .unwrap_or((loaded.width, loaded.height));

        // Get the display path (handles animation frames and filters).
        // For animations the path points at the current frame's cached PNG.
        let path = if let Some(ref anim_state) = self.image_state.animation {
            let frame_index = anim_state.current_frame;

            if frame_index >= loaded.frame_cache_paths.len() {
                return div()
                    .size_full()
                    .child(cx.new(|_cx| ErrorDisplay::new("Invalid frame index".to_string())))
                    .into_any_element();
            }
            let cached_path = &loaded.frame_cache_paths[frame_index];
            let path_ok = !cached_path.as_os_str().is_empty() && cached_path.exists();

            if path_ok {
                cached_path.clone()
            } else {
                return div()
                    .size_full()
                    .child(
                        cx.new(|_cx| ErrorDisplay::new("Failed to load image frame".to_string())),
                    )
                    .into_any_element();
            }
        } else {
            // Static image priority: full SVG re-raster (no region) → rasterized → original.
            // The in-memory filtered image is handled below via `filtered_source`.
            let full_reraster = self
                .svg_reraster_path
                .as_ref()
                .filter(|_| self.svg_reraster_region.is_none());
            full_reraster
                .or(loaded.rasterized_path.as_ref())
                .unwrap_or(&loaded.path)
                .clone()
        };

        // Apply zoom to image dimensions
        let zoomed_width = (width as f32 * self.image_state.zoom) as u32;
        let zoomed_height = (height as f32 * self.image_state.zoom) as u32;

        // Get pan offset
        let (pan_x, pan_y) = self.image_state.pan;

        // Main image area with zoom indicator overlay
        let zoom_level = self.image_state.zoom;
        let is_fit = self.image_state.is_fit_to_window;

        // Priority: saved slot > GPU pipeline output > B/C/G filtered output
        //           > file path.
        let slot_candidate = self.active_slot.and_then(|s| {
            self.saved_slots[(s - 3) as usize]
                .as_ref()
                .map(|slot| &slot.render)
        });
        let gpu_candidate = if slot_candidate.is_none() && self.gpu_pipeline_enabled {
            loaded.gpu_pipeline_render.as_ref()
        } else {
            None
        };
        let (image_source, image_id): (gpui::ImageSource, ElementId) =
            if let Some(render_image) = slot_candidate {
                let id = ElementId::Name(format!("slot-{}", render_image.id.0).into());
                (gpui::ImageSource::Render(render_image.clone()), id)
            } else if let Some(render_image) = gpu_candidate {
                let id = ElementId::Name(format!("gpu-{}", render_image.id.0).into());
                (gpui::ImageSource::Render(render_image.clone()), id)
            } else if let Some(ref render_image) = loaded.filtered_render {
                let id = ElementId::Name(format!("filtered-{}", render_image.id.0).into());
                (gpui::ImageSource::Render(render_image.clone()), id)
            } else {
                // The loader read only the header, so a damaged file is first
                // noticed here.
                if is_decoded_here(&path)
                    && let Some(Err(e)) = use_decoded_image(&path, window, cx)
                {
                    let message = match e {
                        ImageCacheError::Asset(message) => message,
                        e => e.to_string().into(),
                    };
                    let text_color = Colors::text_for_background(background_color);
                    return div()
                        .size_full()
                        .child(cx.new(|_cx| ErrorDisplay::new(message).with_text_color(text_color)))
                        .into_any_element();
                }
                let id = ElementId::Name(format!("image-{}", path.display()).into());
                (file_image_source(&path), id)
            };

        let mut container = div()
            .size_full()
            .bg(rgb(((background_color[0] as u32) << 16)
                | ((background_color[1] as u32) << 8)
                | (background_color[2] as u32)))
            .overflow_hidden()
            .relative();

        // Nearest-neighbor overlay: the visible part pre-magnified to one
        // texel per device pixel.  Placed on whole device pixels, which
        // GPUI's layout keeps, so its bilinear sampler reproduces it exactly.
        // It replaces the image: over it, translucent pixels would be blended
        // twice.
        if let Some(overlay) = self.nearest_overlay_to_draw() {
            let s = overlay.key.scale_factor;
            let (ox, oy) = overlay.image_origin;
            let left = ((ox * zoom_level + pan_x) * s).round() / s;
            let top = ((oy * zoom_level + pan_y) * s).round() / s;
            container = container.child(
                img(gpui::ImageSource::Render(overlay.render.clone()))
                    .id(ElementId::Name(
                        format!("nearest-{}", overlay.render.id.0).into(),
                    ))
                    .debug_selector(|| "nearest-overlay".into())
                    .w(px(overlay.device_size.0 as f32 / s))
                    .h(px(overlay.device_size.1 as f32 / s))
                    .absolute()
                    .left(px(left))
                    .top(px(top)),
            );
        } else if !self.nearest_waiting {
            container = container.child(
                img(image_source)
                    .id(image_id)
                    .debug_selector(|| "image".into())
                    .w(px(zoomed_width as f32))
                    .h(px(zoomed_height as f32))
                    .absolute()
                    .left(px(pan_x))
                    .top(px(pan_y)),
            );
        }

        // Overlay sharp viewport-only SVG re-raster on top of the base image
        if let (Some(rr_path), Some(region)) = (&self.svg_reraster_path, &self.svg_reraster_region)
        {
            if rr_path.exists() {
                let screen_x = region.svg_x * zoom_level + pan_x;
                let screen_y = region.svg_y * zoom_level + pan_y;
                let screen_w = region.svg_w * zoom_level;
                let screen_h = region.svg_h * zoom_level;
                container = container.child(
                    img(rr_path.clone())
                        .id(ElementId::Name(
                            format!("svg-reraster-{}", rr_path.display()).into(),
                        ))
                        .w(px(screen_w))
                        .h(px(screen_h))
                        .absolute()
                        .left(px(screen_x))
                        .top(px(screen_y)),
                );
            }
        }

        // Preload next frame for animations
        if let Some(ref anim_state) = self.image_state.animation {
            let next_frame_index = (anim_state.current_frame + 1) % anim_state.frame_count;
            if next_frame_index < loaded.frame_cache_paths.len() {
                let next_frame_path = &loaded.frame_cache_paths[next_frame_index];
                if !next_frame_path.as_os_str().is_empty() && next_frame_path.exists() {
                    container = container.child(
                        img(next_frame_path.clone())
                            .w(px(zoomed_width as f32))
                            .h(px(zoomed_height as f32))
                            .absolute()
                            .left(px(-10000.0))
                            .top(px(0.0))
                            .opacity(0.0),
                    );
                }
            }
        }

        // Preload pending SVG re-raster (GPU cache priming before swap)
        if let Some(ref pending_path) = self.pending_svg_reraster_path {
            if pending_path.exists() {
                let preload_id = ElementId::Name(
                    format!("pending-svg-reraster-{}", pending_path.display()).into(),
                );
                container = container.child(
                    img(pending_path.clone())
                        .id(preload_id)
                        .w(px(zoomed_width as f32))
                        .h(px(zoomed_height as f32))
                        .absolute()
                        .left(px(-10000.0))
                        .top(px(0.0))
                        .opacity(0.0),
                );
            }
        }

        // Preload next/previous images in navigation list
        for preload_path in &self.preload_paths {
            if preload_path.exists() {
                let preload_id =
                    ElementId::Name(format!("preload-{}", preload_path.display()).into());
                container = container.child(
                    img(file_image_source(preload_path))
                        .id(preload_id)
                        .w(px(zoomed_width as f32))
                        .h(px(zoomed_height as f32))
                        .absolute()
                        .left(px(-10000.0))
                        .top(px(0.0))
                        .opacity(0.0),
                );
            }
        }

        if show_zoom_indicator {
            container = container.child(cx.new(|_cx| {
                ZoomIndicator::new(
                    zoom_level,
                    is_fit,
                    Some((width, height)),
                    overlay_transparency,
                    font_size_scale,
                )
            }));
        }

        // Add processing indicator if filters are being processed
        if self.is_processing_filters {
            container = container.child(cx.new(|_cx| {
                ProcessingIndicator::new(
                    "Processing filters...",
                    overlay_transparency,
                    font_size_scale,
                )
            }));
        }

        // Add animation indicator if this is an animated image
        if let Some(ref anim_state) = self.image_state.animation {
            container = container.child(cx.new(|_cx| {
                AnimationIndicator::new(
                    anim_state.current_frame,
                    anim_state.frame_count,
                    anim_state.is_playing,
                    overlay_transparency,
                    font_size_scale,
                )
            }));
        }

        container.into_any_element()
    }
}

impl Render for ImageViewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .track_focus(&self.focus_handle)
            .focus(|s| s)
            .size_full()
            .bg(Colors::background())
            .child(self.render_view([0x1e, 0x1e, 0x1e], 204, 1.0, true, window, cx))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    // Not `use super::*`: that would bring in `gpui::test`, which shadows `#[test]`.
    use super::{
        DecodedImageAsset, GpuJob, ImageViewer, RenderOutput, RenderResult, decode_to_render_image,
        file_image_source, forget_failed_decode,
    };
    use crate::gpu::{UnifiedParams, VibranceParams};
    use gpui::{
        AssetLogger, Context, Entity, ImageSource, IntoElement, Render, TestAppContext,
        VisualTestContext, Window, px, size,
    };
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, atomic::AtomicBool, mpsc};

    /// A viewer showing a 2 × 1 image, last processed at 2×, whose next GPU
    /// run has ended with `result`.
    fn viewer_after_gpu_run(
        path: &Path,
        result: RenderResult,
        cancelled: bool,
        cx: &mut TestAppContext,
    ) -> ImageViewer {
        image::RgbImage::new(2, 1).save(path).unwrap();
        let mut viewer = ImageViewer::new(cx.update(|cx| cx.focus_handle()));
        viewer.load_image(path.to_path_buf());
        let loaded = viewer.current_image.as_mut().unwrap();
        let (render, size) = render_output(4, 2);
        loaded.gpu_pipeline_render = Some(render);
        loaded.gpu_pipeline_render_size = Some(size);

        let (tx, rx) = mpsc::channel();
        tx.send(result).unwrap();
        viewer.gpu_job = Some(GpuJob {
            handle: rx,
            cancel: Arc::new(AtomicBool::new(cancelled)),
            params: UnifiedParams::default(),
            frame_idx: None,
        });
        viewer
    }

    fn render_output(w: u32, h: u32) -> RenderOutput {
        let frame = image::Frame::new(image::RgbaImage::new(w, h));
        let render = gpui::RenderImage::new(smallvec::SmallVec::from_elem(frame, 1));
        (Arc::new(render), (w, h))
    }

    #[gpui::test]
    fn a_failed_gpu_run_shows_the_source_and_keeps_the_error(cx: &mut TestAppContext) {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("a.png");
        let mut viewer = viewer_after_gpu_run(&path, Err("no luck".into()), false, cx);
        assert_eq!(viewer.display_dimensions(), Some((4, 2)));

        assert!(viewer.check_gpu_processing());

        assert_eq!(viewer.display_dimensions(), Some((2, 1)));
        assert_eq!(viewer.gpu_error.as_deref(), Some("no luck"));
    }

    #[gpui::test]
    fn a_gpu_error_is_dropped_when_the_image_or_settings_change(cx: &mut TestAppContext) {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("a.png");
        let changes: [fn(&mut ImageViewer); 4] = [
            |v| v.update_gpu_pipeline(UnifiedParams::default()),
            |v| v.reset_gpu_pipeline(),
            |v| v.load_image_async("b.png".into(), None, false),
            |v| v.clear(),
        ];
        for change in changes {
            let mut viewer = viewer_after_gpu_run(&path, Err("no luck".into()), false, cx);
            assert!(viewer.check_gpu_processing());
            change(&mut viewer);
            assert_eq!(viewer.gpu_error, None);
        }
    }

    #[gpui::test]
    fn a_cancelled_gpu_run_reports_no_error(cx: &mut TestAppContext) {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("a.png");
        let mut viewer = viewer_after_gpu_run(&path, Err("no luck".into()), true, cx);

        assert!(!viewer.check_gpu_processing());

        assert_eq!(viewer.display_dimensions(), Some((4, 2)));
        assert_eq!(viewer.gpu_error, None);
    }

    #[gpui::test]
    fn a_failed_gpu_run_of_a_closed_image_reports_no_error(cx: &mut TestAppContext) {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("a.png");
        let mut viewer = viewer_after_gpu_run(&path, Err("no luck".into()), false, cx);
        viewer.clear();

        assert!(!viewer.check_gpu_processing());

        assert_eq!(viewer.gpu_error, None);
    }

    #[gpui::test]
    fn a_good_gpu_run_is_shown(cx: &mut TestAppContext) {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("a.png");
        let mut viewer = viewer_after_gpu_run(&path, Ok(render_output(8, 4)), false, cx);

        assert!(viewer.check_gpu_processing());

        assert_eq!(viewer.display_dimensions(), Some((8, 4)));
        assert_eq!(viewer.gpu_error, None);
    }

    #[gpui::test]
    fn an_unreadable_source_is_a_gpu_error(cx: &mut TestAppContext) {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("a.png");
        let mut viewer = viewer_after_gpu_run(&path, Err(String::new()), true, cx);
        viewer.gpu_job = None;
        std::fs::remove_file(&path).unwrap();

        viewer.update_gpu_pipeline(UnifiedParams {
            vibrance: Some(VibranceParams {
                amount: 0.5,
                saturation: 0.0,
            }),
            ..Default::default()
        });

        assert!(viewer.gpu_error.is_some());
        assert_eq!(viewer.display_dimensions(), Some((2, 1)));
    }

    #[test]
    fn decode_to_render_image_gives_tga_pixels_in_bgra_order() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("shot.tga");
        let mut rgb = image::RgbImage::new(2, 1);
        rgb.put_pixel(0, 0, image::Rgb([10, 20, 30]));
        rgb.put_pixel(1, 0, image::Rgb([40, 50, 60]));
        rgb.save_with_format(&path, image::ImageFormat::Tga)
            .unwrap();

        let render = decode_to_render_image(&path).unwrap();

        let size = render.size(0);
        assert_eq!((size.width.0, size.height.0), (2, 1));
        assert_eq!(
            render.as_bytes(0).unwrap(),
            &[30, 20, 10, 255, 60, 50, 40, 255]
        );
    }

    #[test]
    fn decode_to_render_image_reports_an_undecodable_file() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("broken.tga");
        std::fs::write(&path, b"not a tga").unwrap();

        assert!(decode_to_render_image(&path).is_err());
    }

    /// Whether a window showing the file at `path` ends up with an error.
    fn shows_an_error(path: &Path, cx: &mut TestAppContext) -> bool {
        let (viewer, cx) = cx.add_window_view(|_, cx| {
            let mut viewer = ImageViewer::new(cx.focus_handle());
            viewer.load_image(path.to_path_buf());
            viewer
        });
        viewer.read_with(cx, |v, _| assert!(v.error_message.is_none()));
        cx.run_until_parked();
        // A test window has no frames, so it is not redrawn after a decode.
        viewer.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        cx.debug_bounds("error-display").is_some()
    }

    #[gpui::test]
    fn an_image_damaged_past_its_header_shows_an_error(cx: &mut TestAppContext) {
        let dir = tempfile::TempDir::new().unwrap();
        let tga = dir.path().join("a.tga");
        image::RgbImage::new(4, 4).save(&tga).unwrap();
        assert!(!shows_an_error(&tga, cx));

        let cut = dir.path().join("cut.tga");
        std::fs::write(&cut, &std::fs::read(&tga).unwrap()[..20]).unwrap();
        assert!(shows_an_error(&cut, cx));
    }

    #[cfg(target_os = "macos")]
    #[gpui::test]
    fn a_damaged_heic_shows_an_error(cx: &mut TestAppContext) {
        let good = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/heic/quadrants.heic");
        assert!(!shows_an_error(&good, cx));

        let dir = tempfile::TempDir::new().unwrap();
        let damaged = dir.path().join("damaged.heic");
        let mut bytes = std::fs::read(&good).unwrap();
        let mdat = bytes.windows(4).position(|w| w == b"mdat").unwrap();
        bytes[mdat + 4..].fill(0);
        std::fs::write(&damaged, bytes).unwrap();
        assert!(shows_an_error(&damaged, cx));
    }

    #[gpui::test]
    fn a_failed_decode_is_tried_again_once_forgotten(cx: &mut TestAppContext) {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("a.tga");
        image::RgbImage::new(4, 4).save(&path).unwrap();
        let whole = std::fs::read(&path).unwrap();
        std::fs::write(&path, &whole[..20]).unwrap();
        assert!(shows_an_error(&path, cx));

        std::fs::write(&path, &whole).unwrap();
        cx.update(|cx| forget_failed_decode(&path, cx));
        assert!(!shows_an_error(&path, cx));
    }

    #[gpui::test]
    fn forgetting_starts_no_decode(cx: &mut TestAppContext) {
        let path = std::path::PathBuf::from("never_shown.tga");
        cx.update(|cx| {
            forget_failed_decode(&path, cx);
            // The first to ask for a decode is the one redrawn after it.
            assert!(cx.fetch_asset::<AssetLogger<DecodedImageAsset>>(&path).1);
        });
    }

    #[test]
    fn file_image_source_decodes_tga_and_heic_itself_and_leaves_the_rest_to_gpui() {
        assert!(matches!(
            file_image_source(Path::new("shot.TGA")),
            ImageSource::Custom(_)
        ));
        assert!(matches!(
            file_image_source(Path::new("IMG_1.HEIC")),
            ImageSource::Custom(_)
        ));
        assert!(matches!(
            file_image_source(Path::new("photo.png")),
            ImageSource::Resource(_)
        ));
    }

    /// Draws the viewer as the app does, with nearest-neighbor zoom on.
    struct NearestView(ImageViewer);

    impl Render for NearestView {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            self.0.update_viewport_size(window.viewport_size());
            self.0.update_nearest_overlay(true, window, cx);
            self.0.render_view([0; 3], 204, 1.0, false, window, cx)
        }
    }

    /// A window about to show the file at `path`.
    fn nearest_window(
        path: PathBuf,
        cx: &mut TestAppContext,
    ) -> (Entity<NearestView>, &mut VisualTestContext) {
        cx.add_window_view(|_, cx| {
            let mut viewer = ImageViewer::new(cx.focus_handle());
            viewer.load_image(path);
            NearestView(viewer)
        })
    }

    /// Whether there is an overlay to draw, and whether the plain image was
    /// drawn.  GPUI never clears `debug_bounds`, so the overlay's would not
    /// show that it is gone.
    fn drawn(view: &Entity<NearestView>, cx: &mut VisualTestContext) -> (bool, bool) {
        (
            view.read_with(cx, |v, _| v.0.nearest_overlay_to_draw().is_some()),
            cx.debug_bounds("image").is_some(),
        )
    }

    /// Apply `change`, redraw once, and return what was `drawn`.
    fn redraw(
        view: &Entity<NearestView>,
        cx: &mut VisualTestContext,
        change: impl FnOnce(&mut ImageViewer),
    ) -> (bool, bool) {
        view.update(cx, |v, cx| {
            change(&mut v.0);
            cx.notify();
        });
        cx.run_until_parked();
        drawn(view, cx)
    }

    #[gpui::test]
    fn a_magnified_image_is_only_ever_drawn_as_its_nearest_overlay(cx: &mut TestAppContext) {
        let dir = tempfile::TempDir::new().unwrap();
        for name in ["a.png", "a.tga"] {
            let path = dir.path().join(name);
            image::RgbaImage::from_pixel(4, 4, image::Rgba([200, 100, 50, 128]))
                .save(&path)
                .unwrap();
            let (view, cx) = nearest_window(path, cx);

            // Not decoded yet: nothing, rather than the smoothed image.
            assert_eq!(drawn(&view, cx), (false, false), "{name}");
            // Decoded: the overlay at once, and not over the image, where
            // translucent pixels would be blended twice.
            cx.run_until_parked();
            assert_eq!(redraw(&view, cx, |_| {}), (true, false), "{name}");
            // The same when the view changes.
            let shown = redraw(&view, cx, |v| v.zoom_in(1.5));
            assert_eq!(shown, (true, false), "{name}");
            let shown = redraw(&view, cx, |v| v.pan(-3000.0, -20.0));
            assert_eq!(shown, (true, false), "{name}");
            // And when a processed version takes its place.
            let shown = redraw(&view, cx, |v| {
                let loaded = v.current_image.as_mut().unwrap();
                loaded.filtered_render = Some(render_output(4, 4).0);
            });
            assert_eq!(shown, (true, false), "{name}");
        }
    }

    #[gpui::test]
    fn the_nearest_overlay_fills_the_window_at_every_pan(cx: &mut TestAppContext) {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("a.png");
        image::RgbImage::new(200, 200).save(&path).unwrap();
        let (view, cx) = nearest_window(path, cx);
        // The second resize is as small as one can be.
        for width in [400.0, 401.0] {
            cx.simulate_resize(size(px(width), px(300.0)));
            redraw(&view, cx, |_| {});
        }
        redraw(&view, cx, |v| {
            v.image_state.is_fit_to_window = false;
            v.image_state.zoom = 10.0;
            v.image_state.pan = (-800.0, -800.0);
        });

        // By one device pixel at a time, past the overlay's padding each way.
        for (dx, dy) in [(0.5, 0.0), (-0.5, 0.0), (0.0, 0.5), (0.0, -0.5)] {
            for _ in 0..150 {
                redraw(&view, cx, |v| v.pan(dx, dy));
                let drawn = cx.debug_bounds("nearest-overlay").unwrap();
                let window = cx.update(|window, _| window.viewport_size());
                assert!(
                    drawn.left() <= px(0.0)
                        && drawn.top() <= px(0.0)
                        && drawn.right() >= window.width
                        && drawn.bottom() >= window.height,
                    "{drawn:?}"
                );
            }
        }
    }

    #[gpui::test]
    fn an_image_that_is_not_magnified_is_drawn_plain(cx: &mut TestAppContext) {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("a.png");
        image::RgbImage::new(4, 4).save(&path).unwrap();
        let (view, cx) = nearest_window(path, cx);
        cx.run_until_parked();
        assert_eq!(redraw(&view, cx, |_| {}), (true, false));

        let shown = redraw(&view, cx, |v| {
            v.image_state.is_fit_to_window = false;
            v.image_state.zoom = 0.5;
        });
        assert_eq!(shown, (false, true));
    }
}
