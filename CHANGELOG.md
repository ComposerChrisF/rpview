# Changelog

All notable changes to RPView will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.35.2] - 2027-01-01

### Fixed
- **With nearest-neighbor zoom on, an image is drawn once, as it should look.**  A magnified image used to appear smoothed and be redrawn sharp an eighth of a second later, on opening it and after every zoom.  The sharp version is now ready in the same frame.
- **Nearest-neighbor zoom no longer makes translucent images look too solid.**  The sharp version was drawn over the smoothed one, so translucent pixels were blended twice; it now takes its place.

## [0.35.1] - 2027-01-01

### Security
- **`zbus` is updated to 5.19.3, for RUSTSEC-2026-0752.**  Only the Linux build uses it.

### Documentation
- **The troubleshooting page explains why a fully transparent HEIC is reported as damaged.**

## [0.35.0] - 2027-01-01

### Added
- **On macOS, HEIC and HEIF photos open** (`.heic`, `.heif`, and the `.hif` of some cameras), turned upright and converted to sRGB.  They preload, filter, sort and filter by type (a new HEIC type group) like the other formats, and are added to the macOS file associations.  The operating system decodes them, so rpview ships no HEVC decoder; Windows and Linux do not open them.
- **A processed HEIC is saved as a PNG when the save format is “same as loaded”.**  rpview cannot write HEIC.  An unprocessed one is still copied as it is.

### Fixed
- **A damaged TGA shows an error instead of a blank window**, as a damaged HEIC does.  Other formats still show the blank window (bug-0064).

## [0.34.2] - 2026-12-31

### Fixed
- **bug-0013: a GPU Pipeline failure is reported.**  A message in the image window says what went wrong, and the unprocessed image is shown.  A failed run used to change nothing and say nothing outside debug builds, so an earlier result could stay on screen under settings it was not made with.  The error for an image that is too large now names the source and output sizes; it used to blame the output even when the source was over the limit.

### Development
- **bug-0023: unit tests no longer touch the user’s settings folder.**  Each test gets a temporary one, where the preset tests used to write to the real one.

## [0.34.1] - 2026-12-31

### Fixed
- **Document Contrast’s Tilt Black-Point and Tilt White-Point start at −0.20 and −0.05.**  They started at 0.00 until Reset all was clicked, so Document Contrast looked different before and after a reset.
- **The GPU Pipeline window says when an image is too large for the GPU to process at the current Resize.**  The output-size line used to vanish, and the Radius and Region Size tooltips still gave an output size.

## [0.34.0] - 2026-12-30

### Added
- **Hovering over Local Contrast’s Radius or Document Contrast’s Region Size shows the size in the output and in the source.**  For regions, it is the size actually in use.

### Changed
- **Radius and Region Size are in source-image pixels, so the look stays the same at every Resize.**  Regions had a 64 px minimum counted in output pixels; the region grid now comes from the source image.

### Fixed
- **bug-0015: the Strength blur’s reach stepped in bands of 30 output pixels; it now follows Radius exactly.**  The change shows at 1x too: a Radius above 30 that is not a multiple of 30 now blurs at its true size, so such presets look a little stronger (45 used to act as 30).  The default of 60 is unchanged.  This differs from the PSP3 original on purpose.
- **The end of the GPU Pipeline window, with the Reset all button, can be scrolled into view.**

## [0.33.0] - 2026-12-30

### Added
- **The GPU Pipeline’s Target row starts with a toggle, in place of the “Target” label.**  It cycles At least → Exactly → At most.  “At least” enlarges smaller images and leaves larger ones alone; “Exactly” does both, as in 0.32.0; “At most” shrinks larger images and leaves smaller ones alone.  An image left alone stays at 1x, with no resampling.  The toggle is dimmed while a Scale factor is selected.

### Changed
- **The default is “At least”, so picking a target no longer shrinks larger images unless asked.**  Reset all returns to it.
- **Presets save the choice (`resize_bound`).**  A preset saved by 0.32.0 with a target loads as “Exactly”, as it behaved then; an older fixed-factor preset leaves the toggle as it is.

## [0.32.0] - 2026-12-30

### Added
- **GPU Pipeline Resize has a Target row (1K, 2K, 4K, 8K).**  A target is a pixel count (4K = as many pixels as 4096 x 4096, 16.8 MP); each image is scaled up or down by the exact factor that reaches it, recomputed on navigation.  The factor is held back to the GPU’s max texture dimension for long panoramas, and the buttons are disabled when the source itself exceeds that limit.
- **A line under the Resize buttons shows the output size, megapixels and factor.**  It is always one line, shrinking to fit.

### Changed
- **The GPU texture cache is also limited by total pixels** (100 MP per LRU), so sets of 8K output cannot pile up to over 6 GB.

### Removed
- **The Auto resize button**, which picked one of the fixed factors to fit within 4096 px.  The 4K target replaces it.

### Fixed
- **bug-0012: the size-dependent resize factor no longer lags behind navigation.**  After moving to another image, it was computed from the previous image’s dimensions.
- **bug-0022: presets record the resize mode.**  They now save `resize_mode`; older presets load as a fixed factor.
- **An in-flight GPU job is cancelled when the next image needs no processing.**  Previously its result could install on the wrong image.  bug-0024 stays open for its other paths.

### Filed
- **plan-0004: capture rpview’s own windows from the command line**, with a prototype in `plans/plan-0004/probe.rs`.

## [0.31.1] - 2026-12-29

### Fixed
- **Security dependency update.**  A targeted `cargo update` clears the seven advisories that failed the Security Audit CI job: `serde_json` 1.0.148 to 1.0.157 (RUSTSEC-2026-0649, -0650, -0659), `url` 2.5.7 to 2.5.9 (RUSTSEC-2026-0592), `zbus` 5.12.0 to 5.19.2 (RUSTSEC-2026-0724, -0740), and `zvariant` 5.8.0 to 5.15.2 (RUSTSEC-2026-0741).  `serde_json` and `url` are compiled into every build; `zbus` and `zvariant` only into the Linux one.

## [0.31.0] - 2026-12-29

### Added
- **TGA (Truevision Targa) images open**, including RLE-compressed and color-mapped files and upper-case `.TGA`; they preload, filter, sort and filter by type (a new TGA type group), and save like the other formats.  GPUI’s own loader cannot identify a TGA (the format has no signature), so rpview decodes it itself and hands GPUI the pixels.  A 32-bit TGA whose header declares no alpha bits is shown opaque (its fourth byte is padding, often zero in game screenshots); one that declares alpha keeps it.  `.tga` is added to the macOS, Windows-installer and Linux file associations.
- **Saving a TGA.**  A processed TGA saved under a `.tga` name is written as a real TGA, and the save dialog has a TGA filter.

### Changed
- **`load_image` picks the format from the file’s content** and falls back to the extension, as the dimension read and GPUI’s display already did.  It is used by filters, the GPU pipeline, slots, nearest-neighbor zoom, and save, so a file whose extension does not match its content now works in those paths too.
- **`image` is pinned to exactly 0.25.9.**  0.25.10 would fix a TGA decoder fault but requires tiff 0.11, and tiff 0.11.3 scrambles RGB TIFFs that have an unspecified extra channel and a horizontal predictor.  Until that is fixed upstream, a true-color TGA carrying an unused palette of a different depth is refused with an error (0.25.9 would panic or scramble it), and 15- and 16-bit TGAs are not supported.  See `TODO.md` § Dependencies Held Back.

### Filed
- **bug-0064** (it predates this change): an image whose header reads but whose pixels do not decode shows a blank window instead of the error overlay.

## [0.30.4] - 2026-11-17

### Fixed
- **bug-0062: the committed `Cargo.lock` no longer depends on a local patch.**  `ccf-gpui-widgets` is now taken from its GitHub repository and pinned in `Cargo.lock` (commit `bd5bd4d`), so CI and fresh clones build the same widgets as the installed app.  CI’s clippy and test steps and the release build now pass `--locked`, so a drifted lockfile fails the build instead of being silently rewritten.  `tools/create-ico/Cargo.lock` loses a stale `[[patch.unused]]` entry.  A new `CLAUDE.md` documents how to move the pin and how to use a local override.

## [0.30.3] - 2026-11-13

### Changed
- **Manifest cleanup for Rust 1.100.**  `package.homepage` is removed from `Cargo.toml`: cargo 1.100’s `redundant_homepage` lint flags it because it named the same URL as `package.repository`.  Nothing in the repository reads the field.

## [0.30.2] - 2026-11-13

### Fixed
- **Security dependency update.**  A targeted `cargo update -p quinn-udp` (0.5.14 to 0.5.16) clears RUSTSEC-2026-0538, “Receive loop can spin after a truncated datagram”, so the Security Audit CI job passes again.  quinn-udp reaches the lockfile through quinn but is not compiled into any rpview build target.

## [0.30.1] - 2026-11-13

### Fixed
- **Build under Rust 1.100.**  Clippy’s `needless_range_loop` flagged the two animation frame-caching loops (`src/components/image_viewer.rs`, `src/utils/image_loader.rs`), which now iterate `frames.iter().enumerate().take(initial_cache_count)`; `chunks_exact_to_as_chunks` flagged the pixel loop in `src/utils/nearest.rs`, which now uses `as_chunks_mut::<4>()`.  Behavior is unchanged.

## [0.30.0] - 2026-11-12

### Added
- **Nearest-neighbor zoom (`N`).**  GPUI 0.2.2’s sprite sampler is hardcoded bilinear, so a zoomed-in image always looked smoothed.  With nearest-neighbor on, the viewer overlays the visible region magnified on the CPU to one texel per device pixel (`src/utils/nearest.rs`), rendered in the background once zoom and pan settle.  Also a toggle in Settings > Viewer Behavior, kept in sync with `N`.
- **Type filter (`Shift+Cmd+F`).**  Limits navigation to images of the current image’s type, in addition to the sort.  The title’s sort label gains an `F` suffix (`+type-filtered`), and the x/y count reflects the filtered list.  The F12 debug overlay shows a Type Filter row.  The README documents both features.

### Fixed
- **Closing Settings no longer reverts app-owned state.**  The light/dark background and the Filter and GPU Pipeline window bounds and open flags were overwritten with the Settings window’s stale copy at close; `AppSettings::keep_app_owned_state` now carries them over.

## [0.29.2] - 2026-11-03

### Changed
- **Machine-local files are no longer tracked.**  `.claude/settings.local.json` and `.install-bin.toml` are removed from the index (the local copies stay on disk) and both are gitignored.  Home-directory paths in `docs/local-contrast-spec.md`, `docs/gpui-image-display-research.md`, and one comment in `src/gpu/mod.rs` now use `~/`.  Older history still holds these paths; rewriting it needs a force-push, which is a separate decision (tracked in `TODO.md`).

## [0.29.1] - 2026-10-29

### Fixed
- **Security dependency updates.**  A targeted `cargo update` (rustls, rustls-webpki, quinn-proto, h2, bytes, crossbeam-epoch, and the quick-xml pulled in through xcb and wayland-scanner) clears all 21 outstanding RustSec advisories, so the Security Audit CI job passes again.  The audit exceptions that papered over them (`.cargo/audit.toml` and four rustls-webpki ignores in `ci.yml`) are removed.
- **Build under Rust 1.99.**  The new clippy lint `chunks_exact_to_as_chunks` flagged nine pixel-buffer loops in the GPU pipeline, the filters, and the app handlers; they now use `as_chunks::<4>()` / `as_chunks_mut::<4>()`, as clippy suggests.  Behavior is unchanged.

### Changed
- **CI test made robust to slow disks.**  `tests/settings_atomic_test.rs` measured fsync latency against wall-clock thresholds, which flaked on slow runners.  The concurrent-reader test now runs for at least 500 ms and at least 10 writes, and the debounced-write test no longer asserts a 5-second budget.
- **CI branch lists** no longer name the retired `master` branch (the default branch is `main`).

## [0.29.0] - 2026-07-21

### Changed
- **“Open With” opens a new window instead of hijacking the current one.**  Double-clicking a second image in Finder used to replace whatever the single rpview window was showing.  Image windows are now peers: each owns its own image list, viewer state, overlays, and floating panels, and a Finder open request gets a window of its own.  The one exception is a request for a file that is already an open window’s current image — that window is brought forward rather than duplicated.  Drag-and-drop is unchanged: a drop targets a specific window, so it still loads there.
- **`Cmd+W` and 3×ESC close the focused window rather than quitting the app.**  The application quits when its last image window closes; `Cmd+Q` still quits outright however many windows are open.  Closing an image window also closes the Filter and GPU Pipeline panels it owns, so they cannot outlive it as orphans.

### Fixed
- **Launch no longer opened a duplicate window.**  AppKit re-delivers each command-line path argument as an `application:openFiles:` event, before the launch callback runs — so `rpview <dir>` was seen twice, once via argv and once as an “open this” request.  Harmless while one window was reused for everything; with per-request windows it opened a second window for the same argument.  The launch echo is now discarded when the command line supplied paths, and kept when it did not (a cold-start Finder double-click, where the event is the only delivery).

## [0.28.1] - 2026-06-07

### Fixed
- **Floating-window keyboard focus.**  ESC now correctly dismisses the GPU Pipeline and Filter floating windows.  Root cause: GPUI 0.2.2 dispatches keystrokes from the synthetic dispatch-tree root when a window’s focus is `None`, placing it _above_ the root `<div>` and its `EscapePressed` handler.  Fix: both windows now explicitly focus their root view on open (`focus_handle.focus(window)`).  Additionally, `on_window_closed` now re-activates the main window when any secondary floating window closes, so keyboard focus (including the 3-press ESC quit shortcut) returns automatically without a manual click.  A global `EscapePressed` fallback via the `forward!` macro ensures the quit shortcut works regardless of which window holds focus.

## [0.28.0] - 2026-05-29

### Removed
- **CPU Local Contrast engine removed entirely.**  The CPU-side DSP pipeline (Local Contrast floating window, sliders, presets, and per-frame batch processing) has been deleted now that the GPU pipeline fully replaces it.  Deleted 6 files: `src/utils/{local_contrast,float_map,color,lc_presets}.rs` and `src/components/{local_contrast_controls,local_contrast_window}.rs`.  All LC actions, keybindings, menu items, app handlers, render-loop polling, and persisted settings have been unwired.  `src/utils/frame_cache.rs` trimmed to keep only the raw-frame caching that powers animation playback (removed `lc_frame_path`/`params_hash`/`purge_image`).  “Clear All Cached Frames” relocated to Settings → Performance.  GPU pipeline and the basic-filters feature are unchanged.

## [0.27.0] - 2026-05-29

### Added
- **Document Contrast decoupled from Local Contrast.**  Document-Style Contrast is now a top-level UI section with its own enable toggle, collapse, and “Region Size” slider — no longer nested under the Local Contrast master enable.  `LcParams` gained a `doc_radius` field so the document gray-point tile grid uses an independent size from Strength/CLAHE’s `radius`.  `get_params` builds `lc: Some(..)` when either section is enabled; Strength/Shadows/Highlights are gated by the LC master enable, document fields by the Document Contrast enable.  `GpuPreset` gained `lc_doc_radius_t` with `#[serde(default)]` (≈0.49 → 60 px) so existing preset JSON loads without changes.  reset/to_preset/apply_preset and the legacy-load test updated accordingly.

## [0.26.0] - 2026-05-29

### Added
- **GPU Document-Style Contrast.**  Port of the CPU `contrast_doc` tone curve to the unified GPU pipeline’s Local Contrast stage.  Two new compute shaders: `lc_doc_stats.wgsl` computes per-tile mean and median from the existing tile histogram, and `lc_doc_apply.wgsl` applies bilinear gray-point interpolation (from neighboring tile means/medians) followed by `contrast_std` and `contrast_doc` curves per pixel.  New `LcParams` fields `doc_amount`, `doc_shadow`, `doc_highlight`; new `DocUniforms` struct; three cached pipelines; a `DocBuffers` `OnceLock`; and a dedicated dispatch block in `unified.rs`.  `GpuPreset` extended with `lc_doc_amount`, `lc_doc_shadow`, `lc_doc_highlight` (all `#[serde(default)]`) so existing preset JSON loads without changes.  GPU Pipeline panel gained a “Document Contrast” sub-section under Local Contrast with Amount, Shadow, and Highlight sliders.

## [0.25.0] - 2026-05-29

### Added
- **Local Contrast CLAHE Shadows and Highlights controls.**  Two new sliders in the Local Contrast stage apply GPU CLAHE (Contrast-Limited Adaptive Histogram Equalization) weighted by source pixel luminance — the per-tile analogue of the Equalize stage’s Shadows/Highlights added in 0.24.0.  Where Equalize uses a single global histogram, CLAHE builds per-tile local histograms so detail recovery adapts to each region of the image.  Three all-GPU compute shaders (no CPU readback): `lc_clahe_histogram.wgsl` fills a tile-major atomic buffer with 256-bin L histograms, `lc_clahe_cdf.wgsl` applies a 2.5× mean contrast clip + redistribute, prefix-sum, and endpoint anchor, and `lc_clahe_apply.wgsl` does bilinear interpolation between neighboring tiles’ CDFs blended via `shadows*(1−L) + highlights*L`.  Tile grid size derives from the existing LC Radius slider (clamped 1–16 tiles/axis, minimum ~64 px per tile); endpoints are hard-anchored so pure black stays black.  `LcParams` gained `shadows` and `highlights` fields with `is_identity` / `has_strength` / `has_clahe` helpers so the LC stage runs its Gaussian-deviation sub-effect and CLAHE sub-effect independently.  New `ClaheUniforms` struct, three cached pipelines, and a `ClaheBuffers` `OnceLock` (256 tiles × 256 bins × 4 bytes = 256 KB each for histogram and CDF).  New `GpuPreset` fields `lc_shadows` and `lc_highlights` (both `#[serde(default)]`) so existing preset JSON loads without changes.

## [0.24.0] - 2026-05-29

### Added
- **Equalize Shadows and Highlights controls.**  Two new sliders in the Equalize stage blend the histogram-equalized L back in weighted by source pixel luminance — the GPU analogue of the CPU local-contrast path’s “Alpha of pure Black” / “Alpha of pure White”.  Per-pixel blend factor = `clamp(amount + shadows*(1−L) + highlights*L, 0, 1)`, so Shadows pushes equalization into dark areas and Highlights into bright areas independently of the Amount slider.  New `EqualizeParams` fields `shadows` and `highlights`; new `GpuPreset` fields `equalize_shadows` and `equalize_highlights` (both `#[serde(default)]`) so existing preset JSON loads without changes.
- **Equalize CDF hard-anchored at endpoints.**  `read_cdf()` now rescales the raw CDF so `cdf[0]→0` and `cdf[255]→1`, stretching the occupied tonal range to fill [0,1] while keeping pure black pure black and pure white pure white.  This magnifies subtle shadow and highlight detail rather than lifting black toward grey as the unanchored CDF did.

### Changed
- **Reverted LC-stage Shadow Detail / Highlight Detail approach** (added in 0.23.0).  That approach amplified the deviation-from-mean term in the LC shader for dark/bright regions but did not achieve the goal of bringing out subtle luminance detail.  `LcParams` is back to `radius` + `strength` only; `shaders/local_contrast.wgsl` returns to plain `L + strength * deviation`.  The renamed `GpuPreset` fields `lc_shadow_detail` / `lc_highlight_detail` (added in 0.23.0) are removed; shadow/highlight detail is now handled in the Equalize stage instead.

## [0.23.0] - 2026-05-29

### Changed
- **GPU Local Contrast: Shadow Detail and Highlight Detail controls.**  “Shadow Lift” and “Highlight Darken” are replaced by “Shadow Detail” and “Highlight Detail” — region-selective amplifiers of the deviation-from-mean term rather than pulls toward the midpoint.  Dark regions get extra local-contrast gain proportional to `shadow_detail`; bright regions get the same via `highlight_detail`.  This matches the CPU path’s `alpha_black`/`alpha_white` semantics and avoids the contrast-flattening effect of the old lift/darken approach.  Slider range widened from 0–1 to 0–2 to match Strength.  `GpuPreset` fields renamed with `#[serde(alias)]` so existing preset JSON loads without changes.  Files: `shaders/local_contrast.wgsl`, `gpu/unified.rs`, `gpu/mod.rs`, `components/gpu_pipeline_controls.rs`, `utils/gpu_presets.rs`

## [0.22.10] - 2026-05-04

### Changed
- `macos_open_handler::register_open_files_handler` now logs (via `debug_eprintln!`) when `class_addMethod` returns false, surfacing the case where a future GPUI version adds its own `application:openFiles:` handler and silently shadows ours.  Previously the BOOL return was discarded into `_success`, leaving “Open With” from Finder broken with no diagnostic.  Code-review followup; no behavior change in current GPUI

## [0.22.9] - 2026-05-04

### Added
- **GPU Equalize stage.**  Histogram equalization on OKLab L joins LC, BC, Vibrance, and Hue as the fifth (and last) stage in the unified GPU pipeline.  Two-pass implementation: `shaders/equalize_histogram.wgsl` does `atomicAdd` into a 256-bin storage buffer; the CPU reads it back, normalizes into a 256-element CDF (`cumulative / total`, with an identity-CDF fallback when the histogram is empty), and uploads it as an f32 LUT; `shaders/equalize_apply.wgsl` does a linearly-interpolated CDF lookup and `mix(L, eq_L, Amount)` per pixel.  Chroma and alpha pass through untouched — equalization is luminance-only and preserves hue.  Stage runs last so the histogram is built on the final perceptual L the user sees after every other adjustment.  Whenever Equalize is enabled the encoder splits around the CPU readback into two submits; every other code path remains single-submit.  New `EqualizeParams { amount: f32 }` (`is_identity` for amount=0) wired through `UnifiedParams` and the GPU Pipeline panel (Equalize section after Hue with an Amount slider).  Three small image-size-independent buffers (256 × 4 = 1 KB each) are cached in a `OnceLock` for the lifetime of the GPU context.  `GpuPreset` extended with `equalize_enabled` and `equalize_amount` (both `#[serde(default)]`) so existing preset files load cleanly without these keys.  Mode slider (per-channel vs L-only) is deferred — L-only is the simpler v1.  Two new GPU tests (zero-amount no-op + full-amount completes) plus a backward-compat preset test bring the suite to 9 GPU tests + 11 preset tests, all passing

## [0.22.8] - 2026-05-04

### Added
- **GPU Pipeline presets.**  New `utils/gpu_presets.rs` mirrors the LC presets module: per-preset JSON files in `{settings_dir}/gpu-presets/`, with a `GpuPreset` struct that captures the full panel state (resize factor + per-stage enable flags + every slider value).  Disabled stages keep their slider values across save/load, so toggling a stage on after applying a preset restores the values it had at save time.  GPU Pipeline panel grew a Presets section at the top: dropdown of saved names with `(Custom)` as the sentinel for unsaved state, name-input + Save / Del buttons.  Enter in the name input saves under that name; Del greys out when no preset is selected.  10 unit tests cover round-trip, name sanitization, sorted listing, overwrite, deletion, and the reserved label

### Changed
- **CPU LC save audit (no code change).**  Verified that `Save File` correctly produces the displayed image for every CPU-LC display state — static `lc_render`, per-frame `lc_frame_renders[current]` (animated), and the resize-aware variants — by tracing the `handle_save_file_impl` → `capture_current_display` → `RenderImage::as_bytes(0)` path against the renderer’s priority chain.  The two paths agree on which render to surface, the per-frame `RenderImage` is constructed identically to the static one (so `as_bytes(0)` returns the right bytes), and `snapshot.width/height` come from the per-frame size tuple so resize-factor LC outputs save at the correct dimensions

## [0.22.7] - 2026-05-04

### Added
- **Persisted GPU Pipeline window bounds + open state.**  New `Appearance.gpu_pipeline_window_bounds: Option<PersistedWindowBounds>` and `gpu_pipeline_window_open: bool` mirror the existing Local Contrast pattern.  `open_gpu_pipeline_window` reads the saved bounds (falling back to a centered 340×620 default) and registers `observe_window_bounds` to persist on move/resize via `save_settings_debounced`.  `on_release` clears the open flag, `close_gpu_pipeline_window` does the same on explicit close, and `main.rs` reopens the panel on launch when it was open at last quit.  Position + size + open-state now survive across sessions

## [0.22.6] - 2026-05-04

### Fixed
- Closing the main window now quits the app even when floating panels (GPU Pipeline, Local Contrast, Filter) are still open.  `cx.on_window_closed` previously checked `cx.windows().is_empty()` and never fired `cx.quit()` while a secondary window held the windows list non-empty.  Registration moved to after the main window opens so the closure can capture its `WindowHandle` and probe liveness via `update(...).is_err()` — when the main entity has been dropped the app quits, which tears down the remaining secondary windows automatically

## [0.22.5] - 2026-05-04

### Added
- **GPU Lanczos resize** replaces the CPU bilinear pre-resize.  New `shaders/lanczos_h.wgsl` (horizontal pass: `Rgba8UnormSrgb` source via hardware sRGB→linear on `textureLoad` → `Rgba16Float` linear intermediate at `(out_w, src_h)`) and `shaders/lanczos_v_oklab.wgsl` (vertical pass folds `linear_srgb_to_oklab` into the second sweep, writing `Rgba16Float` OKLab `buf_a` directly — so the resize path skips the standalone decode dispatch entirely).  Filter scale widens the kernel for downscaling (`max(1, src/dst)` per axis), so a ¼× downscale samples 24 source pixels per output pixel per axis instead of 6.  Visible quality improvement at large downscales; also avoids the CPU→GPU re-upload of the smaller buffer
- `Cmd+Shift+S` (and `Ctrl+Shift+S` on Win/Linux) is now an unadvertised alias for `Save File` — most apps use Cmd+Shift+S for “Save As…”, and rpview’s `Save` already opens a file-name prompt every time, so the muscle-memory shortcut now does what users expect

### Changed
- **Save dialog now runs asynchronously**, fixing a crash when keystrokes (e.g. arrow keys) reach the menu key-equivalent system while the modal `NSSavePanel` is up.  Root cause: `rfd::FileDialog::save_file()` blocks the main thread synchronously while `&mut App` is held; AppKit then dispatches the keystroke through GPUI’s action system, which tries to re-borrow `&mut App` for `handle_next_image` → BorrowMutError → abort.  Fix: synchronously snapshot all dialog inputs + the bytes-to-save into a `SaveSource` enum, hand off to `cx.spawn(...).detach()` which awaits `rfd::AsyncFileDialog::save_file()` and writes the file after the current handler has returned and the borrow is released.  AppKit can then dispatch arrow keys directly to NSSavePanel for file-list navigation, as users expect.  `save_dynamic_image_to_path` promoted from `&self` method to free function (it never used `self`)
- `gpu/cache.rs` split into three independent LRUs (each capacity 4): `sources` keyed on `(src_w, src_h)`, `intermediates` keyed on `(out_w, src_h)`, `outputs` keyed on `(out_w, out_h)`.  Resize-factor scrubbing on a single image (e.g. 1×/½×/¼× toggle) no longer duplicates the source texture across cache entries
- `gpu/device.rs` now requests `adapter.limits()` instead of `Limits::default()` — gives the device the hardware’s full headroom (16384 textures and multi-GB buffers on Apple-M-series, vs. the conservative WebGPU spec defaults of 8192 textures and 256 MB buffers).  Without this, 4× upscale of a multi-MP image was crashing on `create_texture` validation failure deep in the rayon worker
- New `GpuError::OutputTooLarge { width, height, max }` variant; `process_pipeline` early-returns it when source or output dimensions exceed `device.limits().max_texture_dimension_2d`.  The worker thread already handles `Err` gracefully (logs and skips installation), so what was a hard crash is now a no-op
- `gpu_pipeline_controls.rs`: `factor_exceeds_gpu_limits(factor)` checks each resize-button choice against the device’s max texture dim given the current image dimensions; the resize-button helper grew a `disabled: bool` parameter that renders dimmed text and skips the click handler.  2× / 4× buttons now visibly grey out for images where they’d exceed the limit, instead of being clickable but silently no-op
- `TODO.md`: marked Phase 18 “GPU Lanczos resize” as shipped, completing the perf trifecta (worker thread + texture cache + Lanczos)

## [0.22.4] - 2026-05-04

### Changed
- **Texture allocation cache for the GPU pipeline.**  New `gpu/cache.rs` holds a `Mutex`-guarded LRU (capacity 4) keyed on `(width, height)`, each entry the full `TextureSet { source, buf_a, buf_b, output, readback }` a pipeline run needs.  `process_pipeline` runs entirely inside `cache::with_textures` — first call at a new size still allocates; subsequent calls at the same size reuse all five resources.  Eliminates the four-texture + readback-buffer alloc/free cycle that dominated what was left after async dispatch (v0.22.3) took the GPU work off the main thread.  Capacity 4 covers the typical workload (animation playback at one resize factor, user toggling between ¼×/½×/1×, navigating between a couple differently-sized images); LRU evicts on overflow so memory stays bounded
- `gpu/pipeline.rs`: split `upload_source_srgb` into `make_source_srgb` (allocation only) and `write_source_srgb` (per-call `queue.write_texture`), so the cache can hold the texture across runs with only the bytes changing
- `gpu/readback.rs`: split `read_texture_8bpp` into `make_readback_buffer` (allocation only) and `read_into` (per-call copy / map / unpadded copy-out / unmap), with a shared `padded_row_bytes` helper.  Readback buffers can be re-mapped after `unmap()`, so the cached buffer cycles through this on every call
- All cached resources are write-before-read within a single pipeline run (source via `queue.write_texture`, buf_a/b via the decode + stage passes, output via the encode pass, readback as `COPY_DST` sink), so reuse needs no explicit clear step
- `TODO.md`: marked the Phase 18 Performance item “Texture allocation cache” as shipped

## [0.22.3] - 2026-05-04

### Changed
- **GPU pipeline now runs on a worker thread.**  `update_gpu_pipeline` queues work via `spawn_gpu_worker` (rayon) and returns immediately; `check_gpu_processing`, polled each render tick from `app_render.rs`, drains the mpsc and installs the result.  Slider spam coalesces through `pending_gpu_params` (latest queued wins on completion); a cancel `AtomicBool` lets the result handler drop a stale render so a newer dispatch doesn’t briefly flash the previous params on screen.  At most one worker is in flight at a time, mirroring the CPU LC pattern.  Acceptable cost at preview resize factors stays in the same 30 ms ballpark; full-res 24 MP work no longer stutters the main thread
- New `GpuJob` struct + `gpu_job: Option<GpuJob>` and `pending_gpu_params: Option<UnifiedParams>` fields on `ImageViewer`.  Result type reuses `LcResult` (`Option<(Arc<RenderImage>, (u32, u32))>`) since both async paths produce the same payload shape
- Zoom rescale moved from an eager pre-spawn adjustment to the install path (`with_size_aware_change` in `check_gpu_processing` and the `no_effect` clear path).  Avoids a ~50 ms in-flight visual glitch where a resize-factor switch used to flash the image at the new zoom against the old buffer before snapping back; tradeoff is that the apparent zoom now updates when the worker completes rather than the moment of the click
- `app_render.rs` calls `check_gpu_processing` each render tick and `request_animation_frame()`s while `is_processing_gpu()` so the channel gets polled promptly after slider release
- `TODO.md`: marked the Phase 18 Performance item “Background-thread GPU processing” as shipped

## [0.22.2] - 2026-05-04

### Added
- **Animation frames now run through the GPU pipeline.**  Frame advancement (auto-playback in `app_render.rs`, manual stepping via the next/previous-frame keys in `handle_next_frame`/`handle_previous_frame`) now calls `reapply_gpu_pipeline_if_active` so each new frame is processed under the active GPU stages.  Previously `update_gpu_pipeline` only fired on image switch, so animated GIFs/WEBPs played back showing raw frames even with stages enabled
- **Per-frame GPU cache** for animations.  New `LoadedImage.gpu_frame_renders: Vec<Option<(Arc<RenderImage>, (u32, u32))>>` mirrors the existing `lc_frame_renders` shape — sized to the frame count, empty for static images.  Looped playback’s first pass populates the cache; the second pass is O(1) `Arc` clones with no GPU work, and scrubbing back to a previously-processed frame is instant.  Cleared whenever the pipeline parameters change (so a stale render from a previous slider position never installs)

### Changed
- `update_gpu_pipeline` cache key is now frame-aware via `cached_gpu_pipeline_frame_idx: Option<usize>` — a frame change with unchanged params no longer hits the previous frame’s cached render.  Static images carry `frame_idx = None`, which trivially matches across calls so the static-image cache behaviour is unchanged
- `reset_gpu_pipeline` and the `no_effect` (every stage identity, resize=1×) branch in `update_gpu_pipeline` now also blank `gpu_frame_renders`, so disabling the pipeline really does drop all cached per-frame output
- `TODO.md`: marked the two Phase 18 functional-gap items “GIF/animation playback through the GPU pipeline” and “Animation per-frame GPU cache” as shipped

## [0.22.1] - 2026-05-03

### Added
- GPU pipeline auto-applies on image switch when `gpu_pipeline_enabled` (the “show processed” side of the 1/2 toggle) and the params have a real effect (some stage enabled or `resize_factor != 1.0`).  Pressing `1` to view the source remains a sticky “compare against source as I navigate” mode — the auto-apply is skipped silently in that state.  New `reapply_gpu_pipeline_if_active` in `app_handlers.rs`, called immediately after `reapply_local_contrast_if_active` in the post-load completion block

### Changed
- `TODO.md`: added Phase 18 (GPU Pixel-Shader Pipeline) section with a 17-item shipped checklist (v0.22.0 surface) and a deferred-work backlog organized into Functional gaps (GPU Equalize, animation playback through the pipeline, per-frame GPU cache), Performance (background-thread processing, texture allocation cache, GPU Lanczos resize), and Polish (persisted window bounds, CPU LC save audit, presets) buckets

## [0.22.0] - 2026-05-02

### Added
- **GPU pixel-shader filter pipeline.**  New `src/gpu/` module hosts a standalone wgpu instance (independent of GPUI’s blade-graphics renderer) running WGSL compute shaders ported from PixelShaderPaint3.  Single unified pipeline does sRGB→OKLab decode once, runs every enabled stage in OKLab, encodes back to sRGB BGRA once.  Stages (in fixed order): Local Contrast (PSP3 algorithm — Gaussian-blur-of-OKLab-L deviation enhancement), Brightness/Contrast, Vibrance (with Saturation merged in after vibrance scaling), Hue Rotation.  Each stage’s params are `Option`-wrapped so disabling a stage skips its dispatch entirely; an “all stages off + resize=1×” call short-circuits to a CPU channel-swap and never touches the GPU
- **GPU Pipeline floating window** (Shift+Cmd+G or View menu).  Single window with collapsible sections per stage, each with an enable checkbox + sliders.  Resize is a row of explicit buttons (¼×, ½×, 1×, 2×, 4×, Auto), where Auto picks the largest discrete factor that keeps the longer image dimension ≤ 4096 px.  LC Radius is logarithmic (4–1000 px range, fine control near low end) and resize-aware — a “60 px” radius is sent to the shader as 240 px when previewing at 4× so the perceptual reach stays constant.  Hue slider centers on 0.5 = 0° with ±180° travel.  Midpoint slider (in the LC section) is the shared pivot for both LC’s shadow/highlight blend and BC’s contrast scaling
- **GPU pipeline integrates with the existing slot system.**  New `gpu_pipeline_enabled` flag on the viewer is parallel to `lc_enabled`: pressing `1` (DisableFilters) flips both off so the raw source shows; `2` flips them back on, instantly re-displaying the cached output.  Ctrl+3..9 stores the currently-displayed GPU output to a slot; 3..9 recalls.  The display priority is: active slot → GPU pipeline → per-frame/static LC → CPU brightness/contrast/gamma → raw file
- **Save File now serializes the processed image.**  Whatever is on screen — slot recall, GPU pipeline, per-frame or static LC, or CPU brightness/contrast/gamma — gets saved.  The implementation pulls BGRA bytes from the displayed `RenderImage` via `gpui::RenderImage::as_bytes(0)`, swaps channels back to RGBA, and writes via the user’s chosen format.  Falls through to an atomic byte-for-byte copy of the original file only when no processing is active

### Changed
- Display priority chain in `ImageViewer::render_view` now includes the GPU pipeline output between active slot and CPU LC.  `effective_image_size` consults `gpu_pipeline_render_size` first (via the new `gpu_pipeline_enabled` flag) so zoom math and the readout reflect the actual displayed pixel grid
- `update_gpu_pipeline` adjusts `image_state.zoom` by `old_eff_factor / new_eff_factor` whenever the effective resize factor changes (toggling stages on/off, changing the resize button, or going to identity).  Works in both fit-to-window and free-zoom modes — in fit mode the new zoom equals what `fit_to_window` would recompute for the new effective size, so the image stays visually fit across resize changes
- `capture_current_display` (used by Ctrl+3..9 slot stores and the new Save path) mirrors the renderer’s full priority chain including per-frame LC for animations.  Promoted to `pub(crate)` so save handlers can reuse it
- `handle_disable_filters` / `handle_enable_filters` (the `1` / `2` keys) now toggle `gpu_pipeline_enabled` alongside the existing LC and filter flags, so the GPU pipeline output participates in the A/B comparison flow
- New `wgpu = "25"`, `pollster = "0.4"`, `bytemuck` direct dependencies.  Naga 25.0.1 is shared with GPUI’s transitive dep tree

## [0.21.4] - 2026-04-30

### Fixed
- Saved zoom/pan no longer drift on navigate-back when the image had been viewed at LC `resize_factor != 1.0` and the LC render is gone after reload.  Symptom: navigate to an image, process at 4×, zoom to 100%, navigate away and back — the image rendered at ~4× too small in the upper-left corner because the saved `zoom = 1.0` had been calibrated against the 4× LC dimensions but the restored view fell back to source dimensions.  State now carries `saved_effective_size`, and `set_image_state` rescales zoom on restore so the apparent on-screen size and pan position are preserved across the round trip

### Changed
- `ImageState` gained `saved_effective_size: Option<(u32, u32)>` (width, height of the displayed pixel grid at save time). `get_image_state` populates it; `set_image_state` runs `rescale_for_size_change(saved, current)` after applying the state.  Pre-existing cached states without the field skip the rescale on first restore and self-heal on the next save

## [0.21.3] - 2026-04-30

### Fixed
- Shift+Cmd+P / Shift+Ctrl+P (Process All Frames) no longer pauses the animation.  Single-frame Apply still auto-pauses (so the user can compare result to source), but batch processing leaves playback running because the streaming/atomic-swap fallback handles unprocessed frames gracefully
- Navigating away from a fully-processed animated GIF and back used to show “Failed to load image frame” or render only the first GIF frame as the LC fallback.  The previously-saved per-frame LC cache is now rehydrated from disk automatically (when `lc_enabled` and a complete on-disk cache exists for the current parameters), and the renderer’s animated LC-enabled fallback uses the current frame’s cached PNG instead of the GIF file (which only ever shows frame 0)
- The async loader pre-caches frames 0–2; if the user’s restored `current_frame` was elsewhere (e.g. they paused on frame 5 before navigating away), the renderer would error on return.  The current frame is now cached on disk synchronously at the moment per-image state is restored

### Changed
- `reapply_local_contrast_if_active` now runs the disk-rehydrate path for animated images regardless of the Auto Process toggle (a disk-cache hit is essentially free), and only falls through to the recompute path when Auto Process is on and the cache is incomplete
- Renderer’s path resolution for animations is unified: animated images always resolve to `frame_cache_paths[current_frame]` (with a graceful fallback to the GIF file only when both LC and raw caches are missing), so the LC priority chain always has the _current_ unprocessed frame available as a fallback rather than the first frame of the GIF

## [0.21.2] - 2026-04-30

### Fixed
- The image used to visually jump when its effective display size changed mid-session: switching between processed and unprocessed views at LC `resize_factor != 1.0`, animating through a GIF whose frames have differing sizes (same aspect ratio), and the moment a streaming LC frame arrived for the current frame all left zoom and pan stale.  Zoom/pan now rescales so the image stays visually anchored across:
  - Animation frame transitions (next/prev key, auto-play tick) — so frames at different sizes don’t shift on screen
  - Per-frame LC arrival in streaming mode — the boundary between “showing unprocessed source” and “showing LC result at a different resolution” no longer pops
  - Atomic-swap completion when a re-process at new params lands

### Changed
- `effective_image_size` is now frame-aware: takes an `Option<usize>` frame index and prefers per-frame LC dimensions, then per-frame source dimensions, falling back to file dimensions only when neither is available. `display_dimensions()` passes the current animation frame so reads always reflect what’s actually on screen
- New `ImageViewer::with_size_aware_change(closure)` helper consolidates the snapshot-mutate-rescale pattern used by `set_lc_enabled`, `recall_slot`, `clear_active_slot`, the single-frame LC arrival, the LC batch streaming path, and the atomic-swap completion.  New `ImageViewer::set_current_frame(idx)` routes all frame-index mutations through it, so the auto-play tick and `]`/`[` handlers now rescale automatically when frame dimensions differ

## [0.21.1] - 2026-04-30

### Fixed
- “Process All Frames” on a fully-processed animated GIF re-loaded every frame from disk (visible progress bar, redundant work) instead of recognizing the work was already done.  Now: when every frame is already in memory at the requested params, the call is a no-op (just refreshes the visible LC pixel for the current frame)
- “Process All Frames” on a partially-processed animation (some frames done, e.g. after a cancelled batch) used to reprocess every frame from scratch.  Now resumes — only the unfilled slots are processed, populated slots are kept

### Changed
- `spawn_lc_batch` now builds a per-frame work plan: each frame is independently classified as Skip (already in memory), Load (cached PNG exists on disk), or Compute (run LC and persist).  Replaces the all-or-nothing disk-cache-hit branch with mixed dispatch, so a partial disk cache from an earlier cancelled run is reused frame-by-frame
- Debug logs include a one-line breakdown of each batch (`N frames: X skip, Y load from disk, Z compute`) so cache hit rates are visible during development

## [0.21.0] - 2026-04-30

### Added
- Persistent on-disk frame cache for animated images at `dirs::cache_dir()/rpview/cache/` (`~/Library/Caches/rpview/cache/` on macOS, `%LOCALAPPDATA%\rpview\cache\` on Windows).  Both unprocessed decoded frames and Local Contrast (LC) outputs are cached and reused across sessions
- New `src/utils/frame_cache.rs` module: stable FNV-1a hashing for image identity (`{path_fnv16}_{mtime}`) and parameter identity (8 hex digits via canonical serde_json), plus `purge_image`/`purge_all`/`total_size` helpers
- Disk-cache-hit short-circuit in `spawn_lc_batch`: when every frame’s LC PNG already exists on disk for the requested params, results stream back from disk without recomputation
- LC outputs are persisted inside the batch worker — saved as RGBA PNGs keyed by image and parameter hash
- Atomic-swap rebuild for re-processing: when a previously-complete LC cache is being rebuilt with new params, results stream into a pending buffer and only swap into the visible view when fully complete (no frame-by-frame flicker)
- `Shift+Cmd+P` / `Shift+Ctrl+P` shortcut and “Apply Local Contrast (All Frames)” View menu item: processes all frames if the image is animated, falls back to single-frame `Apply` otherwise
- “Clear Cache for This Image” and “Clear All Cached Frames” buttons in the Local Contrast controls window.  Toast confirms bytes freed
- 4 unit tests in `frame_cache.rs` covering FNV-1a stability, parameter hash determinism, and missing-file behavior

### Changed
- Animation playback no longer blocks while LC is mid-batch; unfilled frames fall back to the unprocessed source so the user sees motion immediately while processing continues.  Removes the prior “Process all frames first to play with LC” gating toast
- First-time LC batch streaming displays processed frames as they arrive (slots without a result yet show the unprocessed source — visible “flash” at the boundary, but the user sees progress immediately rather than waiting for the entire batch)

### Fixed
- Disk leak: per-frame raw PNGs were previously written via `tempfile::Builder::tempfile().keep()` to `/tmp` and never deleted, accumulating across sessions.  They now live in the proper platform cache directory and are deletable via the new Clear Cache buttons

## [0.20.6] - 2026-04-30

### Changed
- Settings writes are now atomic (`tempfile::NamedTempFile` + `persist`) — a crash mid-write can no longer truncate `settings.json`
- Floating-window bounds observers (Filter, Local Contrast) now coalesce save requests through a 250 ms debouncer; a drag-resize that previously fired hundreds of disk writes now fires at most ~4/sec
- `--help` (long form) now documents exit codes (0/1/2) and the settings-file location + window-title template placeholders, so the binary is self-describing for agents/scripters; short `-h` is unchanged
- macOS `application:openFiles:` handler declared `unsafe extern "C-unwind"` to match objc2’s `Imp` ABI, eliminating an ABI-tag mismatch in the function-pointer transmute
- `Histogram::bins`/`cumsum` switched from `Vec<f32>` to `[f32; 256]` — eliminates ~16k allocator calls per Local Contrast pass on a 4K image
- `FloatMap::to_rgba8`/`to_bgra_image`: hoisted the `Option<alpha>` discriminant check out of the per-pixel loop (two branches around the loop, branch-free body)
- `is_supported_image`/`is_svg`: replaced `to_string_lossy().to_lowercase()` with `eq_ignore_ascii_case` — no per-call `String` allocation
- `main`: CLI parses before settings load, so `--help`/`--version` short-circuit cleanly without I/O
- Doc-only: clarified the per-image-state cache eviction policy in `AppState` (was misleadingly labeled “LRU”)

### Removed
- Dead-code helper filter functions (`apply_brightness`, `apply_contrast`, `apply_gamma`, `apply_contrast_to_channel`); the LUT-based `apply_filters` / `apply_filters_to_bgra` path has been the production code path for several releases.  Integration tests in `tests/filter_test.rs` ported to call `apply_filters` directly

### Added
- `tests/settings_atomic_test.rs`: roundtrip, overwrite, concurrent reader-writer race (verifies no partial reads), nonexistent-parent error, and burst smoke tests for the atomic settings write path
- `debug_eprintln!` diagnostic when GPUI’s `GPUIApplicationDelegate` class is missing (so a future GPUI rename surfaces a visible signal in dev builds rather than silently breaking “Open With”)

## [0.20.5] - 2026-04-18

### Security
- Replaced predictable temp file names (PID+timestamp) with `tempfile::NamedTempFile` for secure, atomic creation with random names — eliminates TOCTOU race in SVG rasterization and animation frame caching
- Image saves (Cmd+S) now use atomic write-to-temp-then-rename, preventing file corruption on crash mid-write

### Changed
- Moved `tempfile` crate from dev-dependencies to main dependencies
- Updated TODO.md: marked completed Settings UI items (Steps 2–4, 6, 9–10) and Reveal in Finder

## [0.20.4] - 2026-04-18

### Fixed
- Window title template expansion now handles multi-byte UTF-8 characters correctly (was treating all characters as single-byte)

### Changed
- Replaced hand-rolled `Display`/`Error`/`From` impls on `AppError` with `thiserror` derive macros (-38 lines)
- Extracted duplicated LUT-building logic in `apply_filters` into shared `build_filter_lut` function
- Replaced `ImageState` clone in `DebugOverlayConfig` with 3 scalar field copies (avoids cloning `Vec<u32>` frame durations on every render tick)
- Replaced `.is_some()` + `.unwrap()` patterns with idiomatic `if let Some(...)` in LC cache-hit paths
- Replaced `.expect()` panics with `let-else` early returns + debug logging in filter/LC worker setup
- Moved filter and single-frame LC workers from `std::thread::spawn` to `rayon::spawn` (batch LC worker stays on a dedicated thread to avoid pool starvation)
- Added `LcBatchResult` and `LcResult` type aliases for LC worker channel types
- Added section comments to `LoadedImage` and `ImageViewer` structs for navigation

## [0.20.3] - 2026-04-18

### Changed
- Renamed LC “Preview” to “Auto Process”: when ON, every slider change triggers processing; when OFF, slider changes don’t process but the current display is preserved (no longer forced back to unprocessed)
- Cmd/Ctrl+P (Apply LC) now always processes AND displays the result immediately
- Closing the main window now quits the app (floating palette windows no longer linger)

## [0.20.2] - 2026-04-18

### Fixed
- Keyboard shortcuts now work when the Filter or Local Contrast floating window has focus (arrows, zoom, pan, 1/2/3 slots, Cmd+F, Cmd+L, etc.)

## [0.20.0] - 2026-04-17

### Changed
- Click-and-drag now pans the image directly (spacebar no longer required)
- Local Contrast Preview defaults to OFF (use Cmd/Ctrl+P to apply, “2” to view)

### Added
- Cmd+P / Ctrl+P global shortcut to apply current LC settings without turning on Preview; result is accessible via the “2” key
- “Auto” resize option in LC panel: picks the factor (0.25x-4x) that brings the largest axis closest to 4K without exceeding it
- Per-image LC Preview on/off state: each image remembers whether Preview was enabled, restored when navigating back

## [0.19.0] - 2026-04-17

### Added
- Local Contrast processing for animated GIF/WebP images (Option D hybrid):
  - Auto-pauses animation when LC is enabled
  - Processes the current frame on demand (per-frame LC cache)
  - Frame stepping (arrow keys) triggers LC reprocessing with cache hits on revisit
  - “Process All Frames” batch button in LC panel with progress and cancellation
  - Animation playback with LC applied once all frames are processed
  - Toast message when attempting to resume playback before all frames are processed

### Fixed
- LC on animated images no longer shows “Image not loaded” errors
- LC no longer processes only frame 0 regardless of which frame is displayed

## [0.18.3] - 2026-04-17

### Changed
- Extracted `format_window_title` into dedicated `window_title` module with single-pass template expansion (was 5 chained `.replace()` allocations)
- Replaced `thread::sleep` in LRU eviction test with deterministic `Instant` backdating

### Fixed
- Strengthened cache eviction test assertion from `<=` to exact `assert_eq!`
- Filter extreme-values test now uses actual boundary values (±100 brightness/contrast, 0.1–10.0 gamma) plus beyond-clamp inputs
- Removed stale double blank lines left by prior test deletions
- Added comment explaining `recursion_limit = "256"` (required by GPUI derive macros)

## [0.18.2] - 2026-04-16

### Fixed
- Windows build: upgrade `windows` crate 0.58 → 0.61 to resolve windows-core version conflict with GPUI transitive dependencies

## [0.18.1] - 2026-04-16

### Changed
- Use Ctrl+3–9 for slot store on all platforms (was Cmd+3–9 on macOS)

## [0.18.0] - 2026-04-16

### Added
- Image save/recall slots: Ctrl+3–9 saves a snapshot of the current display (raw, filtered, or LC-processed) into a numbered slot; plain 3–9 recalls it
- Zoom and pan rescale automatically on slot transitions so the apparent image position stays constant

### Fixed
- LC parameter cache was never populated, causing every Preview re-enable to recompute from scratch
- `set_lc_enabled` and `check_lc_processing` now use `display_dimensions()` so LC changes don’t incorrectly rescale zoom while a slot is displayed

## [0.17.4] - 2026-04-16

### Fixed
- Toggling Preview off no longer discards the rendered LC buffer — turning Preview back on with unchanged params is now instantaneous
- At most one LC worker thread is ever in flight; extra requests are queued, preventing memory spikes during rapid slider scrubbing

## [0.17.3] - 2026-04-16

### Changed
- When the effective image size changes (LC result with non-1× resize, or 1/2 A/B toggle), zoom is rescaled inversely so the image stays in the same screen position for clean A/B comparison

## [0.17.2] - 2026-04-16

### Changed
- Viewer now treats LC output pixel dimensions as the effective image size: 100% zoom, fit-to-window, pan constraints, and the resolution indicator all reflect the output, not the source

## [0.17.1] - 2026-04-16

### Changed
- Consolidated LC processing state into `LcJob` struct
- Cache planar FloatMap on LoadedImage to skip per-tick f32 conversion (saves 6–20 ms on large images)
- Add `Parameters::is_identity()` to replace duplicate noop checks

## [0.17.0] - 2026-04-16

### Changed
- ESC now closes Filter and Local Contrast windows before counting toward the triple-ESC quit sequence

## [0.16.1] - 2026-04-15

### Changed
- LC preset UI: dropdown and name input are now on separate rows for better readability

## [0.16.0] - 2026-04-15

### Added
- Local Contrast presets: save, load, and delete named parameter sets (stored as JSON in settings directory)
- Preset UI with dropdown selector, name input, Save/Delete buttons
- Preview toggle above the resize row — off suppresses LC render and cancels in-flight compute

### Fixed
- Moving alpha-black/white sliders or toggling document mode with other sliders at zero no longer silently produces no effect

## [0.15.0] - 2026-04-15

### Changed
- Remove fast-path algorithm (integral-image proxy diverged too much from faithful histogram equalization)
- Add pre-LC resize toggle (1/4×, 1/2×, 1×, 2×, 4×) using Lanczos3 resampling
- LC automatically re-applies when navigating to a new image

## [0.14.0] - 2026-04-15

### Added
- Reset button in Local Contrast dialog
- Collapsible Advanced section (Use Fast Path, Use Median Gray-Point, Document Mode)
- LC window position and open state persist across launches
- Help overlay entry for Shift+Cmd+L

## [0.13.0] - 2026-04-15

### Added
- Fast-path algorithm using integral-image box mean (orders-of-magnitude faster on large images)
- Progress percentage in LC status label (“Processing... 55%”)
- 1/2 keys toggle Local Contrast for instant A/B comparison (works from LC and Filter dialogs too)

### Changed
- LC dialog default size increased to 380×440 to fit all controls

## [0.12.0] - 2026-04-15

### Added
- Local Contrast dialog (Shift+Cmd+L / Shift+Ctrl+L) with three sliders: Contrast, Lighten Shadows, Darken Highlights
- Background OkLCh processing on rayon thread pool with cancellation
- Status indicator (Processing / Ready)
<!-- typo disable-next-line punctuation-inside-quote -->
- View menu entries: “Local Contrast...” and “Reset Local Contrast”

## [0.11.4] - 2026-04-15

### Changed
- Parallelize local-contrast hot paths with rayon (sRGB↔OkLCh conversion, histogram grid, per-pixel processing)
- Add cancellation support via feedback callback

## [0.11.3] - 2026-04-15

### Added
- Port of FraleyMusic-ImageDsp `LocallyNormalizeLuminance` algorithm to Rust using OkLCh color space
- Full parameter surface: contrast, document-contrast, lighten-shadows, darken-highlights, alpha-black/white, median/mean gray-point

## [0.11.2] - 2026-04-15

### Added
- `FloatMap`: planar f32 bitmap with exact round-trip to `RgbaImage`
- sRGB ↔ OkLCh color space conversion (Ottosson’s Oklab matrices)
- `docs/local-contrast-spec.md`: language-neutral spec derived from C# original

## [0.11.1] - 2026-04-14

### Changed
- Replace temp-PNG round-trip with in-memory filter pipeline — filter ticks now take ~5–15 ms instead of 100–300 ms on large images
- Cache decoded source image per filter session

## [0.11.0] - 2026-04-14

### Changed
- Filter panel is now a separate floating always-on-top OS window (was an in-window overlay)
- Filter window position and open state persist across launches
- Platform-specific always-on-top: `NSFloatingWindowLevel` (macOS), `HWND_TOPMOST` (Windows), `WM_TRANSIENT_FOR` (Linux)

## [0.10.1] - 2026-04-14

### Changed
- Shift+WASD/IJKL fast-pan now scales by zoom level so each keypress steps a fixed number of image pixels regardless of zoom

## [0.10.0] - 2026-04-14

### Added
- Type+Alpha/Modified composite sort mode (Shift+Cmd+T): groups images by file type, then by alpha or mtime
- Plain 1/2 keys toggle filters (was Cmd+1/Cmd+2)

## [0.9.4] - 2026-03-15

### Fixed
- LRU cache never updated `last_accessed` on read, causing eviction of recently-viewed states

### Changed
- Optimize filter pixel iteration with direct slice access
- Gate diagnostic prints behind `debug_eprintln!` macro for silent release builds
- Reduce settings_window.rs by ~250 lines with `create_stepper!`/`create_toggle!` macros

## [0.9.3] - 2026-03-15

### Fixed
- Zoom Shift+minus keybindings not matching (Shift+- produces `_` on US keyboards)
- Pan shortcut help text showing modifier twice
- Clippy and formatting warnings

### Changed
- Help overlay uses platform-native glyphs (⇧/⌥ on macOS) for modifier keys

## [0.9.2] - 2026-03-15

### Fixed
- Shift+minus zoom-out keybinding not firing on US keyboards

## [0.9.1] - 2026-03-15

### Changed
- Default window title format now includes comma separator: `{filename} ({sm}, {index}/{total})`

## [0.9.0] - 2026-03-15

### Added
- `{sm}` and `{sortmode}` template parameters for window title format setting
- Sort mode indicator visible in title bar by default

## [0.8.5] - 2026-03-15

### Fixed
- Sort mode ignored on drag-drop and Finder “Open With” — images always appeared in alphabetical order regardless of setting

## [0.8.4] - 2026-03-14

### Fixed
- Startup sort mode: CLI was pre-sorting alphabetically before AppState applied the configured default, so Modified Date mode still showed alphabetical order

## [0.8.3] - 2026-03-14

### Fixed
- Sort mode switching not preserving current image — `sort_images()` now restores position after reordering

## [0.8.2] - 2026-03-14

### Added
- Sort mode indicator in debug overlay (F12)

## [0.8.1] - 2026-03-13

### Changed
- Code review round 3: deduplicate file dialog extensions, atomic SVG temp filenames, reuse preload Vec per frame, persistent DebugOverlay entity

## [0.8.0] - 2026-03-13

### Added
- Windows icon and version resource embedding via winresource crate
- ICO generation tooling and security reviews

## [0.7.11] - 2026-03-12

### Fixed
- Windows menu dropdowns rendering behind content (wrap in `deferred(anchored())`)
- Windows action dispatch not firing from menu items
- Arrow key navigation not reachable in focus chain on Windows

## [0.7.10] - 2026-03-12

### Fixed
- Windows test binaries silently swallowing output due to `/SUBSYSTEM:WINDOWS` linker flag applying to all targets

## [0.7.9] - 2026-03-11

### Changed
- Rename package from `rpview-gpui` to `rpview`

## [0.7.8] - 2026-03-10

### Fixed
- Cross-platform compilation issues (borrow, context, mutability)
- Menu bar return types on Linux/Windows (`Div` → `Stateful<Div>`)
- CI: Windows/Linux menu_bar Clone, security audit ignores, Metal toolchain step
- Drag sentinel at (0,0), format_shortcut double-Cmd, mutex unwrap panic, animation eprintln in release

### Changed
- Split main.rs from 2834 → 446 lines (new `app_handlers.rs`, `app_render.rs`, `app_keybindings.rs`)
- macOS shortcuts use native ⌘⇧⌥ glyphs in UI
- Deduplicate pan/zoom/filter/file-import handlers

## [0.7.7] - 2026-03-09

### Changed
- Code review round 2: clippy fixes, dead code removal, let-else patterns, `sort_by_cached_key` for performance, eliminate double GIF decode (-598 lines)

## [0.7.6] - 2026-03-09

### Changed
- Switch ccf-gpui-widgets to crates.io dependency; fix CI workflows

## [0.7.5] - 2026-03-09

### Fixed
- Toggle reset button alignment
- Show app version in Settings header

## [0.7.4] - 2026-03-09

### Changed
- Settings rows restructured to proper two-column layout with reset buttons in left margin

## [0.7.3] - 2026-03-09

### Changed
- Reset buttons placed in fixed-width left margin so setting titles align

## [0.7.2] - 2026-03-09

### Changed
- Per-setting reset buttons moved to left of property titles

## [0.7.1] - 2026-03-09

### Fixed
- Reset button icon size increased from 12px to 15px
- Text contrast on light backgrounds: added `Colors::text_for_background()` for luminance-aware text color

## [0.7.0] - 2026-03-09

### Added
- Per-setting reset buttons (“↺”) in Settings window — grayed when at default, active with green hover when changed

## [0.6.3] - 2026-03-09

### Fixed
- Cmd+0 always called `set_one_hundred_percent` on both branches, never toggling back to fit-to-window
- `0` key used `adjust_pan_for_zoom` when switching to fit-to-window instead of fully centering

## [0.6.2] - 2026-03-09

### Fixed
- Keyboard zoom (+/-) now anchors on viewport center instead of image center, matching scroll-wheel zoom behavior

## [0.6.1] - 2026-03-09

### Fixed
- Pan direction mode signs inverted (pan values are CSS left/top, not scroll offsets)

## [0.6.0] - 2026-03-09

### Added
- Pan direction mode setting: Move Image vs Move Viewport (WASD/IJKL behavior)

## [0.5.1] - 2026-02-22

### Changed
- Redesign delete confirmation as card with filename, full path, and styled red button
- Toast notifications moved to bottom-center

## [0.5.0] - 2026-02-22

### Added
- File delete with confirmation dialog (Cmd+Delete → Trash, Shift+Cmd+Delete → permanent)
- Toast notifications for delete outcomes
- ESC to cancel delete confirmation

## [0.4.1] - 2026-02-22

### Fixed
- ccf-gpui-widgets dependency path corrected after directory reorganization

## [0.4.0] - 2026-02-20

### Added
- Toggle zoom/size indicator visibility with `T` key
- Dark/light background toggle with `B` key (both colors configurable in Settings > Appearance)

## [0.3.1] - 2026-02-20

### Changed
- Version display moved from zoom indicator to help overlay

## [0.3.0] - 2026-02-20

### Added
- Dynamic SVG re-rendering at current zoom level for always-crisp vector display
- Viewport-only rendering with padding for large SVGs
- Background thread with debounce and cancel support

## [0.2.1] - 2026-02-19

### Fixed
- SVG text rendering: load system fonts into fontdb (was empty by default)
- Cache font database via OnceLock to avoid repeated ~50 ms font discovery

### Added
- Version indicator in zoom overlay
- SVG UTI in macOS Info.plist

## [0.2.0] - 2026-02-19

### Added
- SVG file support via resvg rasterization

## [0.1.0] - 2026-02-19

### Added
- Image viewing: PNG, JPEG, BMP, GIF (animated), TIFF, ICO, WebP (animated)
- Arrow key navigation with preloaded adjacent images (zero-latency transitions)
- Five-speed zoom (normal, fast, slow, incremental, scroll-wheel at cursor)
- Z+drag dynamic zoom
- WASD/IJKL pan with three speed tiers, Space+drag pan
- Per-image state memory (zoom, pan, filters) with LRU cache (1,000 images)
- Real-time brightness, contrast, and gamma filters (background thread processing)
- Animated GIF/WebP playback with play/pause (`O`) and frame stepping (`[`/`]`)
- File operations: open dialog, save with filters, save to Downloads
- External viewer hand-off (Cmd+Alt+V, with optional quit)
- External editor (Cmd+E)
- Reveal in Finder/Explorer (Cmd+R)
- Drag and drop (files, folders, or mixed)
- Help overlay (H/?/F1), debug overlay (F12)
- Alphabetical and modified-date sorting (Shift+Cmd+A / Shift+Cmd+M)
- Interactive settings window (Cmd+,) with full UI for all 30+ settings
- GPU texture preloading for instant navigation
- Progressive animation frame caching (3-phase strategy)
- Async image loading with cancellation
- Cross-platform support (macOS, Windows, Linux)
- macOS .app bundle with DMG creation
- Windows icon and version resource embedding
- macOS “Open With” / Finder integration
- CI/CD with GitHub Actions
