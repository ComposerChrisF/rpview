//! Sliders + enable checkboxes for the unified GPU pixel-shader pipeline.
//!
//! Single window — five sections (Resize, LC, BC, Vibrance, Hue), each with
//! an enable checkbox and a collapse toggle (Resize is global, no enable).
//! Disabled stages are skipped entirely in the pipeline; collapsed sections
//! just hide their sliders.
//!
//! Events:
//!   * `ParametersChanged` fires on every slider tick, on enable/collapse
//!     toggle, and on resize-button click (a fixed factor or a target size).  The parent app rebuilds
//!     [`crate::gpu::UnifiedParams`] via [`GpuPipelineControls::get_params`]
//!     and feeds the viewer.
//!   * `ResetRequested` clears every stage to its default and disables it.

use crate::gpu::resize::output_dimensions;
use crate::gpu::{
    BcParams, EqualizeParams, HueParams, LcParams, ResizeBound, ResizeMode, ResizeTarget,
    UnifiedParams, VibranceParams, clahe_grid,
};
use crate::utils::gpu_presets::{self, GpuPreset};
use crate::utils::style::{Colors, Spacing, scaled_text_size};
use ccf_gpui_widgets::prelude::{
    Dropdown, DropdownEvent, Slider, SliderEvent, TextInput, TextInputEvent, Tooltip,
    scrollable_vertical,
};
use gpui::prelude::FluentBuilder;
use gpui::*;

#[derive(Clone, Debug)]
pub enum GpuPipelineControlsEvent {
    ParametersChanged,
    ResetRequested,
}

/// Discrete resize choices the user can pick from explicit buttons.
pub const RESIZE_CHOICES: [f32; 5] = [0.25, 0.5, 1.0, 2.0, 4.0];

/// LC Radius slider bounds — _in source-image pixels_; the pipeline applies
/// the resize factor.  The slider position itself is
/// normalized to 0..1 and mapped logarithmically across this range so a
/// drag of 5 % near the bottom shifts the radius by a few pixels while a
/// 5 % drag near the top shifts it by tens.
const MIN_DISPLAYED_RADIUS: f32 = 4.0;
const MAX_DISPLAYED_RADIUS: f32 = 1000.0;
const DEFAULT_DISPLAYED_RADIUS: f32 = 60.0;

/// `t ∈ [0, 1]` → radius (px).  Logarithmic.
fn radius_t_to_displayed(t: f32) -> f32 {
    let ln_min = MIN_DISPLAYED_RADIUS.ln();
    let ln_max = MAX_DISPLAYED_RADIUS.ln();
    (ln_min + t * (ln_max - ln_min)).exp()
}

/// Inverse of `radius_t_to_displayed`.  Used to seed the slider from a
/// desired radius value.
fn radius_displayed_to_t(displayed: f32) -> f32 {
    let ln_min = MIN_DISPLAYED_RADIUS.ln();
    let ln_max = MAX_DISPLAYED_RADIUS.ln();
    let clamped = displayed.clamp(MIN_DISPLAYED_RADIUS, MAX_DISPLAYED_RADIUS);
    (clamped.ln() - ln_min) / (ln_max - ln_min)
}

pub struct GpuPipelineControls {
    pub font_size_scale: f32,

    /// Vertical scroll state for the panel — kept across renders so the
    /// scroll position survives slider changes (which trigger re-renders).
    pub scroll_handle: ScrollHandle,

    /// Currently-selected discrete factor (used in `ResizeMode::Factor`).
    pub resize_factor: f32,
    /// Whether the effective factor is `resize_factor` or is computed from
    /// `image_dimensions`.
    pub resize_mode: ResizeMode,
    /// Which images a target size changes (used in `ResizeMode::Target`).
    pub resize_bound: ResizeBound,
    /// Dimensions of the image the pipeline applies to, set by the app when an
    /// image loads.
    pub image_dimensions: Option<(u32, u32)>,

    pub lc_enabled: bool,
    pub lc_expanded: bool,
    pub lc_radius: Entity<Slider>,
    pub lc_strength: Entity<Slider>,
    pub lc_shadows: Entity<Slider>,
    pub lc_highlights: Entity<Slider>,
    pub lc_midpoint: Entity<Slider>,

    // --- Document-Style Contrast (own top-level section, own size) ---
    pub lc_doc_enabled: bool,
    pub lc_doc_expanded: bool,
    pub lc_doc_radius: Entity<Slider>,
    pub lc_doc_contrast: Entity<Slider>,
    pub lc_doc_mix: Entity<Slider>,
    pub lc_doc_tilt_black: Entity<Slider>,
    pub lc_doc_tilt_white: Entity<Slider>,
    pub lc_doc_adjust_bw: bool,
    pub lc_doc_adjust_xition: bool,
    pub lc_doc_use_median: bool,

    pub bc_enabled: bool,
    pub bc_expanded: bool,
    pub bc_brightness: Entity<Slider>,
    pub bc_contrast: Entity<Slider>,

    pub vibrance_enabled: bool,
    pub vibrance_expanded: bool,
    pub vibrance_amount: Entity<Slider>,
    pub vibrance_saturation: Entity<Slider>,

    pub hue_enabled: bool,
    pub hue_expanded: bool,
    pub hue_value: Entity<Slider>,

    pub equalize_enabled: bool,
    pub equalize_expanded: bool,
    pub equalize_amount: Entity<Slider>,
    pub equalize_shadows: Entity<Slider>,
    pub equalize_highlights: Entity<Slider>,

    // --- Presets ---
    pub preset_dropdown: Entity<Dropdown>,
    pub preset_name_input: Entity<TextInput>,
    /// Currently-loaded preset name (None = custom / unsaved).  Drives
    /// the dropdown's selected value and gates the Del button.
    pub current_preset: Option<String>,
}

impl EventEmitter<GpuPipelineControlsEvent> for GpuPipelineControls {}

fn slider(
    cx: &mut Context<GpuPipelineControls>,
    initial: f64,
    min: f64,
    max: f64,
    step: f64,
    precision: usize,
) -> Entity<Slider> {
    let s = cx.new(|cx| {
        // The range comes first: `with_value` clamps to the range set so far,
        // and the widget's own default starts at 0.
        Slider::new(cx)
            .min(min)
            .max(max)
            .with_value(initial)
            .step(step)
            .display_precision(precision)
    });
    cx.subscribe(&s, |_this, _slider, event: &SliderEvent, cx| {
        if let SliderEvent::Change(_) = event {
            cx.emit(GpuPipelineControlsEvent::ParametersChanged);
        }
    })
    .detach();
    s
}

impl GpuPipelineControls {
    pub fn new(font_size_scale: f32, cx: &mut Context<Self>) -> Self {
        // Radius slider position is a normalized 0..1 "knob position";
        // get_params maps it logarithmically to a 4..=1000 px radius.
        let lc_radius = slider(
            cx,
            radius_displayed_to_t(DEFAULT_DISPLAYED_RADIUS) as f64,
            0.0,
            1.0,
            0.001,
            3,
        );
        let lc_strength = slider(cx, 0.5, 0.0, 2.0, 0.01, 2);
        let lc_shadows = slider(cx, 0.0, 0.0, 1.0, 0.01, 2);
        let lc_highlights = slider(cx, 0.0, 0.0, 1.0, 0.01, 2);
        let lc_midpoint = slider(cx, 0.5, 0.1, 0.9, 0.01, 2);

        // Document-Style Contrast knobs (defaults mirror the CPU LC dialog).
        // Its own size slider (independent of the LC Radius), same log mapping.
        let lc_doc_radius = slider(
            cx,
            radius_displayed_to_t(DEFAULT_DISPLAYED_RADIUS) as f64,
            0.0,
            1.0,
            0.001,
            3,
        );
        let lc_doc_contrast = slider(cx, 0.0, -1.0, 1.0, 0.01, 2);
        let lc_doc_mix = slider(cx, 1.0, -1.0, 1.0, 0.01, 2);
        let lc_doc_tilt_black = slider(cx, -0.20, -1.0, 1.0, 0.01, 2);
        let lc_doc_tilt_white = slider(cx, -0.05, -1.0, 1.0, 0.01, 2);

        let bc_brightness = slider(cx, 0.0, -1.0, 1.0, 0.01, 2);
        let bc_contrast = slider(cx, 0.0, -1.0, 2.0, 0.01, 2);

        let vibrance_amount = slider(cx, 0.5, -1.0, 1.0, 0.01, 2);
        let vibrance_saturation = slider(cx, 0.0, -1.0, 1.0, 0.01, 2);

        // Hue slider centered on 0.5 — that's "no rotation."  0.0 = −180°,
        // 1.0 = +180°.  get_params subtracts 0.5 to produce shader turns.
        let hue_value = slider(cx, 0.5, 0.0, 1.0, 0.001, 3);

        let equalize_amount = slider(cx, 0.5, 0.0, 1.0, 0.01, 2);
        let equalize_shadows = slider(cx, 0.0, 0.0, 1.0, 0.01, 2);
        let equalize_highlights = slider(cx, 0.0, 0.0, 1.0, 0.01, 2);

        let preset_dropdown = Self::build_preset_dropdown(None, cx);
        cx.subscribe(&preset_dropdown, Self::on_preset_dropdown_change)
            .detach();

        let preset_name_input = cx.new(|cx| TextInput::new(cx).placeholder("Preset name…"));
        cx.subscribe(
            &preset_name_input,
            |this, input, event: &TextInputEvent, cx| {
                if let TextInputEvent::Enter = event {
                    let name = input.read(cx).content().to_string();
                    this.save_current_as_preset(&name, cx);
                }
            },
        )
        .detach();

        Self {
            font_size_scale,
            scroll_handle: ScrollHandle::new(),
            resize_factor: 1.0,
            resize_mode: ResizeMode::Factor,
            resize_bound: ResizeBound::default(),
            image_dimensions: None,
            lc_enabled: false,
            lc_expanded: true,
            lc_radius,
            lc_strength,
            lc_shadows,
            lc_highlights,
            lc_midpoint,
            lc_doc_enabled: false,
            lc_doc_expanded: true,
            lc_doc_radius,
            lc_doc_contrast,
            lc_doc_mix,
            lc_doc_tilt_black,
            lc_doc_tilt_white,
            lc_doc_adjust_bw: true,
            lc_doc_adjust_xition: true,
            lc_doc_use_median: false,
            bc_enabled: false,
            bc_expanded: true,
            bc_brightness,
            bc_contrast,
            vibrance_enabled: false,
            vibrance_expanded: true,
            vibrance_amount,
            vibrance_saturation,
            hue_enabled: false,
            hue_expanded: true,
            hue_value,
            equalize_enabled: false,
            equalize_expanded: true,
            equalize_amount,
            equalize_shadows,
            equalize_highlights,
            preset_dropdown,
            preset_name_input,
            current_preset: None,
        }
    }

    /// Update the cached image dimensions, which the target mode and
    /// the output-size line depend on.
    pub fn set_image_dimensions(&mut self, dims: Option<(u32, u32)>, cx: &mut Context<Self>) {
        if self.image_dimensions != dims {
            self.image_dimensions = dims;
            cx.notify();
        }
    }

    /// Effective resize factor: `self.resize_factor` in factor mode, or the
    /// factor `resize_bound` allows toward the target size.  In target
    /// mode with unknown image dimensions, falls back to 1.0.
    pub fn effective_resize_factor(&self) -> f32 {
        let target = match self.resize_mode {
            ResizeMode::Factor => return self.resize_factor,
            ResizeMode::Target(target) => target,
        };
        let Some((w, h)) = self.image_dimensions else {
            return 1.0;
        };
        let max_dim = crate::gpu::device::get_context()
            .map(|ctx| ctx.device.limits().max_texture_dimension_2d);
        target.factor_for(self.resize_bound, w, h, max_dim)
    }

    /// `true` when picking `factor` for the current image would produce
    /// dimensions that exceed the GPU's `max_texture_dimension_2d`.  The
    /// `process_pipeline` guard already turns this into a graceful no-op
    /// rather than a crash, but the UI also gates the offending buttons
    /// so the user gets clear "this won't work" feedback instead of a
    /// silent click.  Returns `false` (button enabled) when image
    /// dimensions or the GPU context aren't yet available — the worker's
    /// guard remains the safety net.
    pub fn factor_exceeds_gpu_limits(&self, factor: f32) -> bool {
        let Some((w, h)) = self.image_dimensions else {
            return false;
        };
        let Some(ctx) = crate::gpu::device::get_context() else {
            return false;
        };
        let max_dim = ctx.device.limits().max_texture_dimension_2d;
        let (out_w, out_h) = output_dimensions(w, h, factor);
        out_w > max_dim || out_h > max_dim || w > max_dim || h > max_dim
    }

    /// The factor the output is made at, or `None` when the pipeline refuses
    /// to run because the image is too large for the GPU.
    fn output_factor(&self) -> Option<f32> {
        let factor = self.effective_resize_factor();
        (!self.factor_exceeds_gpu_limits(factor)).then_some(factor)
    }

    /// The line under the Resize buttons, given [`Self::output_factor`].
    fn output_line_text(&self, output_factor: Option<f32>) -> Option<String> {
        let (w, h) = self.image_dimensions?;
        Some(output_factor.map_or_else(
            || NOT_APPLIED.to_string(),
            |factor| output_summary(w, h, factor),
        ))
    }

    /// Tooltips for Radius and Region Size, given [`Self::output_factor`].
    fn size_tooltips(&self, output_factor: Option<f32>, cx: &App) -> (String, String) {
        let Some(factor) = output_factor else {
            return (NOT_APPLIED.to_string(), NOT_APPLIED.to_string());
        };
        let radius = radius_t_to_displayed(self.lc_radius.read(cx).value() as f32);
        let region = radius_t_to_displayed(self.lc_doc_radius.read(cx).value() as f32);
        let Some(dims) = self.image_dimensions else {
            return (
                radius_tooltip(radius, factor),
                radius_tooltip(region, factor),
            );
        };
        let mut radius_text = radius_tooltip(radius, factor);
        // Radius also sets the regions of these two.
        if self.lc_shadows.read(cx).value() > 0.0 || self.lc_highlights.read(cx).value() > 0.0 {
            radius_text = format!(
                "{radius_text}\n\nShadows and Highlights\n{}",
                region_tooltip(radius, dims, factor)
            );
        }
        (radius_text, region_tooltip(region, dims, factor))
    }

    // --- Preset support -----------------------------------------------------

    fn build_preset_dropdown(selected: Option<&str>, cx: &mut Context<Self>) -> Entity<Dropdown> {
        let names = gpu_presets::list_preset_names();
        let mut choices = vec![gpu_presets::CUSTOM_PRESET_LABEL.to_string()];
        choices.extend(names);
        cx.new(|cx| {
            let mut d = Dropdown::new(cx).choices(choices);
            if let Some(name) = selected {
                d = d.with_selected_value(name);
            }
            d
        })
    }

    fn on_preset_dropdown_change(
        &mut self,
        _dd: Entity<Dropdown>,
        event: &DropdownEvent,
        cx: &mut Context<Self>,
    ) {
        if let DropdownEvent::Change(name) = event {
            if name == gpu_presets::CUSTOM_PRESET_LABEL {
                self.current_preset = None;
                return;
            }
            if let Some(preset) = gpu_presets::load_preset(name) {
                self.apply_preset(&preset, cx);
                self.current_preset = Some(name.clone());
                cx.emit(GpuPipelineControlsEvent::ParametersChanged);
            }
        }
    }

    /// Snapshot the full panel state into a `GpuPreset`, suitable for
    /// JSON serialisation.
    fn to_preset(&self, cx: &App) -> GpuPreset {
        GpuPreset {
            resize_factor: self.resize_factor,
            resize_mode: self.resize_mode,
            resize_bound: Some(self.resize_bound),
            lc_enabled: self.lc_enabled,
            lc_radius_t: self.lc_radius.read(cx).value() as f32,
            lc_strength: self.lc_strength.read(cx).value() as f32,
            lc_shadows: self.lc_shadows.read(cx).value() as f32,
            lc_highlights: self.lc_highlights.read(cx).value() as f32,
            lc_midpoint: self.lc_midpoint.read(cx).value() as f32,
            lc_doc_enabled: self.lc_doc_enabled,
            lc_doc_radius_t: self.lc_doc_radius.read(cx).value() as f32,
            lc_doc_contrast: self.lc_doc_contrast.read(cx).value() as f32,
            lc_doc_mix: self.lc_doc_mix.read(cx).value() as f32,
            lc_doc_tilt_black: self.lc_doc_tilt_black.read(cx).value() as f32,
            lc_doc_tilt_white: self.lc_doc_tilt_white.read(cx).value() as f32,
            lc_doc_adjust_bw: self.lc_doc_adjust_bw,
            lc_doc_adjust_xition: self.lc_doc_adjust_xition,
            lc_doc_use_median: self.lc_doc_use_median,
            bc_enabled: self.bc_enabled,
            bc_brightness: self.bc_brightness.read(cx).value() as f32,
            bc_contrast: self.bc_contrast.read(cx).value() as f32,
            vibrance_enabled: self.vibrance_enabled,
            vibrance_amount: self.vibrance_amount.read(cx).value() as f32,
            vibrance_saturation: self.vibrance_saturation.read(cx).value() as f32,
            hue_enabled: self.hue_enabled,
            hue_value: self.hue_value.read(cx).value() as f32,
            equalize_enabled: self.equalize_enabled,
            equalize_amount: self.equalize_amount.read(cx).value() as f32,
            equalize_shadows: self.equalize_shadows.read(cx).value() as f32,
            equalize_highlights: self.equalize_highlights.read(cx).value() as f32,
        }
    }

    /// Restore the panel to a saved `GpuPreset`.  Pushes every value back
    /// onto its slider entity.
    fn apply_preset(&mut self, p: &GpuPreset, cx: &mut Context<Self>) {
        self.resize_factor = p.resize_factor;
        self.resize_mode = p.resize_mode;
        match (p.resize_bound, p.resize_mode) {
            (Some(bound), _) => self.resize_bound = bound,
            // Saved when a target always resized every image.
            (None, ResizeMode::Target(_)) => self.resize_bound = ResizeBound::Exactly,
            (None, ResizeMode::Factor) => {}
        }
        self.lc_enabled = p.lc_enabled;
        self.lc_radius
            .update(cx, |s, cx| s.set_value(p.lc_radius_t as f64, cx));
        self.lc_strength
            .update(cx, |s, cx| s.set_value(p.lc_strength as f64, cx));
        self.lc_shadows
            .update(cx, |s, cx| s.set_value(p.lc_shadows as f64, cx));
        self.lc_highlights
            .update(cx, |s, cx| s.set_value(p.lc_highlights as f64, cx));
        self.lc_midpoint
            .update(cx, |s, cx| s.set_value(p.lc_midpoint as f64, cx));
        self.lc_doc_enabled = p.lc_doc_enabled;
        self.lc_doc_radius
            .update(cx, |s, cx| s.set_value(p.lc_doc_radius_t as f64, cx));
        self.lc_doc_contrast
            .update(cx, |s, cx| s.set_value(p.lc_doc_contrast as f64, cx));
        self.lc_doc_mix
            .update(cx, |s, cx| s.set_value(p.lc_doc_mix as f64, cx));
        self.lc_doc_tilt_black
            .update(cx, |s, cx| s.set_value(p.lc_doc_tilt_black as f64, cx));
        self.lc_doc_tilt_white
            .update(cx, |s, cx| s.set_value(p.lc_doc_tilt_white as f64, cx));
        self.lc_doc_adjust_bw = p.lc_doc_adjust_bw;
        self.lc_doc_adjust_xition = p.lc_doc_adjust_xition;
        self.lc_doc_use_median = p.lc_doc_use_median;
        self.bc_enabled = p.bc_enabled;
        self.bc_brightness
            .update(cx, |s, cx| s.set_value(p.bc_brightness as f64, cx));
        self.bc_contrast
            .update(cx, |s, cx| s.set_value(p.bc_contrast as f64, cx));
        self.vibrance_enabled = p.vibrance_enabled;
        self.vibrance_amount
            .update(cx, |s, cx| s.set_value(p.vibrance_amount as f64, cx));
        self.vibrance_saturation
            .update(cx, |s, cx| s.set_value(p.vibrance_saturation as f64, cx));
        self.hue_enabled = p.hue_enabled;
        self.hue_value
            .update(cx, |s, cx| s.set_value(p.hue_value as f64, cx));
        self.equalize_enabled = p.equalize_enabled;
        self.equalize_amount
            .update(cx, |s, cx| s.set_value(p.equalize_amount as f64, cx));
        self.equalize_shadows
            .update(cx, |s, cx| s.set_value(p.equalize_shadows as f64, cx));
        self.equalize_highlights
            .update(cx, |s, cx| s.set_value(p.equalize_highlights as f64, cx));
    }

    fn save_current_as_preset(&mut self, name: &str, cx: &mut Context<Self>) {
        let name = name.trim();
        if name.is_empty() || name == gpu_presets::CUSTOM_PRESET_LABEL {
            return;
        }
        let preset = self.to_preset(cx);
        if let Err(e) = gpu_presets::save_preset(name, &preset) {
            eprintln!("Failed to save GPU preset: {}", e);
            return;
        }
        self.current_preset = Some(name.to_string());
        self.rebuild_preset_dropdown(cx);
    }

    fn delete_current_preset(&mut self, cx: &mut Context<Self>) {
        let Some(name) = self.current_preset.take() else {
            return;
        };
        let _ = gpu_presets::delete_preset(&name);
        self.rebuild_preset_dropdown(cx);
    }

    fn rebuild_preset_dropdown(&mut self, cx: &mut Context<Self>) {
        let selected = self.current_preset.as_deref();
        self.preset_dropdown = Self::build_preset_dropdown(selected, cx);
        cx.subscribe(&self.preset_dropdown, Self::on_preset_dropdown_change)
            .detach();
        cx.notify();
    }

    /// Per-slider transformations:
    /// * **Radius** and **Region Size** are logarithmic in slider position
    ///   (fine control near the low end) and are in *source* pixels.  The
    ///   pipeline scales them by the resize factor, so the look stays the same
    ///   at every output size.
    /// * **Midpoint** is shared between the LC and BC stages.
    /// * **Hue** slider is centered on 0.5 (no rotation); the shader takes
    ///   turns directly, so we subtract 0.5 here.
    pub fn get_params(&self, cx: &App) -> UnifiedParams {
        let midpoint = self.lc_midpoint.read(cx).value() as f32;
        let resize = self.effective_resize_factor();

        // Local Contrast (Strength/CLAHE) and Document Contrast are gated
        // independently: each section's own enable controls only its own
        // effect, but both ride the single `LcParams` (the doc passes run as
        // a self-contained group right after the LC passes).  When only one
        // side is enabled the other's knobs are forced to neutral so the
        // disabled section contributes nothing.
        let lc_on = self.lc_enabled;
        let doc_on = self.lc_doc_enabled;
        UnifiedParams {
            resize_factor: resize,
            lc: (lc_on || doc_on).then(|| LcParams {
                radius: radius_t_to_displayed(self.lc_radius.read(cx).value() as f32),
                strength: if lc_on {
                    self.lc_strength.read(cx).value() as f32
                } else {
                    0.0
                },
                shadows: if lc_on {
                    self.lc_shadows.read(cx).value() as f32
                } else {
                    0.0
                },
                highlights: if lc_on {
                    self.lc_highlights.read(cx).value() as f32
                } else {
                    0.0
                },
                doc_enabled: doc_on,
                doc_radius: radius_t_to_displayed(self.lc_doc_radius.read(cx).value() as f32),
                doc_contrast: self.lc_doc_contrast.read(cx).value() as f32,
                doc_mix: self.lc_doc_mix.read(cx).value() as f32,
                doc_tilt_black: self.lc_doc_tilt_black.read(cx).value() as f32,
                doc_tilt_white: self.lc_doc_tilt_white.read(cx).value() as f32,
                doc_adjust_bw: self.lc_doc_adjust_bw,
                doc_adjust_xition: self.lc_doc_adjust_xition,
                doc_use_median: self.lc_doc_use_median,
            }),
            bc: self.bc_enabled.then(|| BcParams {
                brightness: self.bc_brightness.read(cx).value() as f32,
                contrast: self.bc_contrast.read(cx).value() as f32,
                midpoint,
            }),
            vibrance: self.vibrance_enabled.then(|| VibranceParams {
                amount: self.vibrance_amount.read(cx).value() as f32,
                saturation: self.vibrance_saturation.read(cx).value() as f32,
            }),
            hue: self.hue_enabled.then(|| HueParams {
                hue: self.hue_value.read(cx).value() as f32 - 0.5,
            }),
            equalize: self.equalize_enabled.then(|| EqualizeParams {
                amount: self.equalize_amount.read(cx).value() as f32,
                shadows: self.equalize_shadows.read(cx).value() as f32,
                highlights: self.equalize_highlights.read(cx).value() as f32,
            }),
        }
    }

    /// Reset every slider to its default and disable every stage.
    pub fn reset_all(&mut self, cx: &mut Context<Self>) {
        self.resize_factor = 1.0;
        self.resize_mode = ResizeMode::Factor;
        self.resize_bound = ResizeBound::default();
        self.lc_enabled = false;
        self.bc_enabled = false;
        self.vibrance_enabled = false;
        self.hue_enabled = false;
        self.equalize_enabled = false;

        self.lc_radius.update(cx, |s, cx| {
            s.set_value(radius_displayed_to_t(DEFAULT_DISPLAYED_RADIUS) as f64, cx)
        });
        self.lc_strength.update(cx, |s, cx| s.set_value(0.5, cx));
        self.lc_shadows.update(cx, |s, cx| s.set_value(0.0, cx));
        self.lc_highlights.update(cx, |s, cx| s.set_value(0.0, cx));
        self.lc_midpoint.update(cx, |s, cx| s.set_value(0.5, cx));
        self.lc_doc_enabled = false;
        self.lc_doc_adjust_bw = true;
        self.lc_doc_adjust_xition = true;
        self.lc_doc_use_median = false;
        self.lc_doc_radius.update(cx, |s, cx| {
            s.set_value(radius_displayed_to_t(DEFAULT_DISPLAYED_RADIUS) as f64, cx)
        });
        self.lc_doc_contrast
            .update(cx, |s, cx| s.set_value(0.0, cx));
        self.lc_doc_mix.update(cx, |s, cx| s.set_value(1.0, cx));
        self.lc_doc_tilt_black
            .update(cx, |s, cx| s.set_value(-0.20, cx));
        self.lc_doc_tilt_white
            .update(cx, |s, cx| s.set_value(-0.05, cx));
        self.bc_brightness.update(cx, |s, cx| s.set_value(0.0, cx));
        self.bc_contrast.update(cx, |s, cx| s.set_value(0.0, cx));
        self.vibrance_amount
            .update(cx, |s, cx| s.set_value(0.5, cx));
        self.vibrance_saturation
            .update(cx, |s, cx| s.set_value(0.0, cx));
        self.hue_value.update(cx, |s, cx| s.set_value(0.5, cx));
        self.equalize_amount
            .update(cx, |s, cx| s.set_value(0.5, cx));
        self.equalize_shadows
            .update(cx, |s, cx| s.set_value(0.0, cx));
        self.equalize_highlights
            .update(cx, |s, cx| s.set_value(0.0, cx));
        cx.emit(GpuPipelineControlsEvent::ResetRequested);
    }
}

/// Slider row with label + numeric readout.
fn slider_row(
    label: &str,
    value: impl IntoElement,
    slider: Entity<Slider>,
    font_size_scale: f32,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(
            div()
                .flex()
                .justify_between()
                .items_center()
                .child(
                    div()
                        .text_size(scaled_text_size(11.0, font_size_scale))
                        .text_color(Colors::text())
                        .child(label.to_string()),
                )
                .child(
                    div()
                        .text_size(scaled_text_size(11.0, font_size_scale))
                        .text_color(rgb(0xAAAAAA))
                        .font_weight(FontWeight::BOLD)
                        .child(value),
                ),
        )
        .child(slider)
}

/// Readout of a size in source pixels, with a tooltip for the size in use.
fn size_readout(id: &'static str, size: f32, tooltip: String) -> impl IntoElement {
    let tooltip = SharedString::from(tooltip);
    div()
        .id(id)
        .child(format!("{size:.0} px"))
        .tooltip(move |_window, cx| cx.new(|_cx| Tooltip::new(tooltip.clone())).into())
}

/// Shown in place of an output size when the GPU cannot hold the image.
const NOT_APPLIED: &str = "Not applied: too large for the GPU";

/// Tooltip for a blur radius, which is applied exactly as set.
fn radius_tooltip(radius: f32, factor: f32) -> String {
    format!(
        "{:.0} px in the output\n{radius:.0} px in the source",
        radius * factor
    )
}

/// Tooltip for a region size.  The image is divided into a whole number of
/// regions, within limits, so the size in use can differ from the one set.
fn region_tooltip(size: f32, (w, h): (u32, u32), factor: f32) -> String {
    let (nx, ny) = clahe_grid(w, h, size);
    let (out_w, out_h) = output_dimensions(w, h, factor);
    let side = |length: u32, count: u32| f64::from(length) / f64::from(count);
    format!(
        "Actual regions:\n{:.0} × {:.0} px in the output\n{:.0} × {:.0} px in the source",
        side(out_w, nx),
        side(out_h, ny),
        side(w, nx),
        side(h, ny),
    )
}

/// Compact checkbox row for a sub-toggle inside a stage section (e.g. the
/// Document-Style Contrast knobs).  The whole row is clickable and runs
/// `toggle_fn`, then emits ParametersChanged.
fn sub_checkbox<F>(
    label: &str,
    checked: bool,
    font_size_scale: f32,
    cx: &mut Context<GpuPipelineControls>,
    toggle_fn: F,
) -> impl IntoElement
where
    F: Fn(&mut GpuPipelineControls) + 'static,
{
    div()
        .id(SharedString::from(format!("gpu-sub-cb-{label}")))
        .flex()
        .items_center()
        .gap(px(8.0))
        .cursor_pointer()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _evt: &MouseDownEvent, _window, cx| {
                toggle_fn(this);
                cx.emit(GpuPipelineControlsEvent::ParametersChanged);
                cx.notify();
            }),
        )
        .child(
            div()
                .w(px(13.0))
                .h(px(13.0))
                .border_1()
                .border_color(rgb(0x888888))
                .rounded(px(2.0))
                .when(checked, |d| d.bg(rgb(0x4080FF))),
        )
        .child(
            div()
                .text_size(scaled_text_size(11.0, font_size_scale))
                .text_color(Colors::text())
                .child(label.to_string()),
        )
}

/// Header row with enable checkbox, title, and collapse caret.
fn stage_header<F1, F2>(
    title: &str,
    enabled: bool,
    expanded: bool,
    font_size_scale: f32,
    on_enable: F1,
    on_expand: F2,
) -> impl IntoElement
where
    F1: Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    F2: Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
{
    let caret = if expanded { "▼" } else { "▶" };
    div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(
            div()
                .id(SharedString::from(format!("gpu-cb-{title}")))
                .w(px(14.0))
                .h(px(14.0))
                .border_1()
                .border_color(rgb(0x888888))
                .rounded(px(2.0))
                .when(enabled, |d| d.bg(rgb(0x4080FF)))
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, on_enable),
        )
        .child(
            div()
                .id(SharedString::from(format!("gpu-h-{title}")))
                .flex_grow()
                .flex()
                .items_center()
                .justify_between()
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, on_expand)
                .child(
                    div()
                        .text_size(scaled_text_size(13.0, font_size_scale))
                        .text_color(Colors::text())
                        .font_weight(FontWeight::BOLD)
                        .child(title.to_string()),
                )
                .child(
                    div()
                        .text_size(scaled_text_size(10.0, font_size_scale))
                        .text_color(rgb(0x888888))
                        .child(caret),
                ),
        )
}

/// Build one resize button.  Caller wires its own cx.listener so the captured
/// factor goes through GPUI's listener machinery cleanly.  When `disabled`
/// is true the button renders dimmed and ignores clicks — used for resize
/// factors that would push the output past the GPU's max texture dim.
fn resize_button(
    label: &'static str,
    active: bool,
    disabled: bool,
    font_size_scale: f32,
    on_click: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let mut button = div()
        .id(SharedString::from(format!("gpu-rs-{label}")))
        .px(px(8.0))
        .py(px(3.0))
        .border_1()
        .rounded(px(3.0))
        .text_size(scaled_text_size(11.0, font_size_scale))
        .child(label);
    if disabled {
        button = button
            .border_color(rgb(0x3a3a3a))
            .text_color(rgb(0x666666))
            .cursor_default();
    } else {
        button = button
            .border_color(rgb(0x666666))
            .text_color(Colors::text())
            .cursor_pointer()
            .when(active, |d| d.bg(rgb(0x4080FF)))
            .on_mouse_down(MouseButton::Left, on_click);
    }
    button
}

/// A row of resize buttons, starting with its label.  The label column has a
/// fixed width, wide enough for every `ResizeBound` label, so the buttons line
/// up and do not move when the bound changes.
fn resize_row(label: impl IntoElement, font_size_scale: f32) -> Div {
    div().flex().flex_wrap().items_center().gap(px(4.0)).child(
        div()
            .w(px(46.0 * font_size_scale + 8.0))
            .flex_shrink_0()
            .whitespace_nowrap()
            .text_size(scaled_text_size(11.0, font_size_scale))
            .text_color(Colors::text())
            .child(label),
    )
}

/// The size the current resize setting gives this image, for example
/// "→ 5461 × 3072 px (16.8 MP, 2.84×)".
fn output_summary(width: u32, height: u32, factor: f32) -> String {
    let (out_w, out_h) = output_dimensions(width, height, factor);
    let megapixels = f64::from(out_w) * f64::from(out_h) / 1.0e6;
    format!("→ {out_w} × {out_h} px ({megapixels:.1} MP, {factor:.2}×)")
}

/// `size`, or the smaller size at which `text` fits `available` on one line.
fn size_to_fit(text: &str, size: Pixels, available: Pixels, window: &Window) -> Pixels {
    let style = window.text_style();
    let width = window
        .text_system()
        .layout_line(text, size, &[style.to_run(text.len())], None)
        .width;
    if width <= available {
        size
    } else {
        // Slightly under, because glyph widths do not scale exactly.
        size * (available / width * 0.98)
    }
}

impl Render for GpuPipelineControls {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let fs = self.font_size_scale;
        let sep = || div().h(px(1.0)).bg(rgba(0x44_44_44_FF));

        // --- Resize section ---
        let output_factor = self.output_factor();
        let resize_mode = self.resize_mode;
        let selected_factor = self.resize_factor;
        let label_for = |f: f32| match f {
            f if (f - 0.25).abs() < 0.001 => "¼×",
            f if (f - 0.5).abs() < 0.001 => "½×",
            f if (f - 1.0).abs() < 0.001 => "1×",
            f if (f - 2.0).abs() < 0.001 => "2×",
            f if (f - 4.0).abs() < 0.001 => "4×",
            _ => "?",
        };
        let mut button_row = resize_row(div().child("Scale"), fs);
        for &f in RESIZE_CHOICES.iter() {
            let active = resize_mode == ResizeMode::Factor && (selected_factor - f).abs() < 0.001;
            let disabled = self.factor_exceeds_gpu_limits(f);
            button_row = button_row.child(resize_button(
                label_for(f),
                active,
                disabled,
                fs,
                cx.listener(move |this, _evt: &MouseDownEvent, _window, cx| {
                    this.resize_mode = ResizeMode::Factor;
                    this.resize_factor = f;
                    cx.emit(GpuPipelineControlsEvent::ParametersChanged);
                    cx.notify();
                }),
            ));
        }
        // Doubles as the row's label, so that the row reads "At least 4K".
        // Dimmed when no target is selected, because it then does nothing.
        let bound_color = if resize_mode == ResizeMode::Factor {
            rgb(0x888888).into()
        } else {
            Colors::text()
        };
        let bound_toggle = div()
            .id("gpu-rs-bound")
            .flex()
            .justify_center()
            .py(px(3.0))
            .border_1()
            .border_color(rgb(0x666666))
            .rounded(px(3.0))
            .cursor_pointer()
            .text_color(bound_color)
            .child(self.resize_bound.label())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _evt: &MouseDownEvent, _window, cx| {
                    this.resize_bound = this.resize_bound.next();
                    cx.emit(GpuPipelineControlsEvent::ParametersChanged);
                    cx.notify();
                }),
            );
        let mut target_row = resize_row(bound_toggle, fs);
        // A target's factor already respects the GPU limit, so a target is out of
        // reach only when the source image itself is too large.
        let source_too_large = self.factor_exceeds_gpu_limits(1.0);
        for target in ResizeTarget::ALL {
            target_row = target_row.child(resize_button(
                target.label(),
                resize_mode == ResizeMode::Target(target),
                source_too_large,
                fs,
                cx.listener(move |this, _evt: &MouseDownEvent, _window, cx| {
                    this.resize_mode = ResizeMode::Target(target);
                    cx.emit(GpuPipelineControlsEvent::ParametersChanged);
                    cx.notify();
                }),
            ));
        }
        let output_line = self.output_line_text(output_factor).map(|text| {
            let available = window.viewport_size().width - Spacing::lg() * 2.0;
            div()
                .text_size(size_to_fit(
                    &text,
                    scaled_text_size(11.0, fs),
                    available,
                    window,
                ))
                .whitespace_nowrap()
                .text_color(rgb(0xAAAAAA))
                .child(text)
        });
        let resize_section = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .text_size(scaled_text_size(13.0, fs))
                    .text_color(Colors::text())
                    .font_weight(FontWeight::BOLD)
                    .child("Resize"),
            )
            .child(button_row)
            .child(target_row)
            .children(output_line);

        // --- Presets section ---
        // Dropdown on its own line; name input + Save / Del on the next.
        // Mirrors the LC controls' preset block.
        let preset_section = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .text_size(scaled_text_size(13.0, fs))
                    .text_color(Colors::text())
                    .font_weight(FontWeight::BOLD)
                    .child("Presets"),
            )
            .child(self.preset_dropdown.clone())
            .child(
                div()
                    .flex()
                    .gap(px(4.0))
                    .items_center()
                    .child(div().flex_grow().child(self.preset_name_input.clone()))
                    .child(
                        div()
                            .id("gpu-preset-save")
                            .flex()
                            .items_center()
                            .justify_center()
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(3.0))
                            .border_1()
                            .border_color(rgba(0x55_55_55_FF))
                            .cursor_pointer()
                            .text_size(scaled_text_size(10.0, fs))
                            .text_color(Colors::text())
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _evt: &MouseDownEvent, _window, cx| {
                                    let name =
                                        this.preset_name_input.read(cx).content().to_string();
                                    this.save_current_as_preset(&name, cx);
                                }),
                            )
                            .child("Save"),
                    )
                    .child(
                        div()
                            .id("gpu-preset-del")
                            .flex()
                            .items_center()
                            .justify_center()
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(3.0))
                            .border_1()
                            .border_color(rgba(0x55_55_55_FF))
                            .cursor_pointer()
                            .text_size(scaled_text_size(10.0, fs))
                            .text_color(Colors::text())
                            .when(self.current_preset.is_some(), |el| {
                                el.on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _evt: &MouseDownEvent, _window, cx| {
                                        this.delete_current_preset(cx);
                                    }),
                                )
                            })
                            .when(self.current_preset.is_none(), |el| {
                                el.text_color(rgb(0x666666))
                            })
                            .child("Del"),
                    ),
            );

        // --- LC section ---
        let lc_radius_t = self.lc_radius.read(cx).value() as f32;
        let lc_radius_displayed = radius_t_to_displayed(lc_radius_t);
        let lc_strength_v = self.lc_strength.read(cx).value();
        let lc_shadows_v = self.lc_shadows.read(cx).value();
        let lc_highlights_v = self.lc_highlights.read(cx).value();
        let lc_midpoint_v = self.lc_midpoint.read(cx).value();
        // Document Contrast is its own top-level section (own enable + own
        // Region Size), so the body below is the controls shown when that
        // section is expanded — built straight-line because its checkboxes
        // need `cx`, which can't be captured inside a `.when(...)` closure.
        let lc_doc_on = self.lc_doc_enabled;
        let lc_doc_expanded = self.lc_doc_expanded;
        let lc_doc_radius_displayed =
            radius_t_to_displayed(self.lc_doc_radius.read(cx).value() as f32);
        let lc_doc_contrast_v = self.lc_doc_contrast.read(cx).value();
        let lc_doc_mix_v = self.lc_doc_mix.read(cx).value();
        let lc_doc_tilt_black_v = self.lc_doc_tilt_black.read(cx).value();
        let lc_doc_tilt_white_v = self.lc_doc_tilt_white.read(cx).value();
        let lc_doc_adjust_bw = self.lc_doc_adjust_bw;
        let lc_doc_adjust_xition = self.lc_doc_adjust_xition;
        let lc_doc_use_median = self.lc_doc_use_median;

        let (lc_radius_tooltip, lc_doc_radius_tooltip) = self.size_tooltips(output_factor, cx);

        let doc_body = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(slider_row(
                "Region Size",
                size_readout(
                    "gpu-doc-region-size",
                    lc_doc_radius_displayed,
                    lc_doc_radius_tooltip,
                ),
                self.lc_doc_radius.clone(),
                fs,
            ))
            .child(slider_row(
                "Contrast",
                format!("{:+.2}", lc_doc_contrast_v),
                self.lc_doc_contrast.clone(),
                fs,
            ))
            .child(slider_row(
                "Mix Doc Contrast",
                format!("{:+.2}", lc_doc_mix_v),
                self.lc_doc_mix.clone(),
                fs,
            ))
            .child(slider_row(
                "Tilt Black-Point",
                format!("{:+.2}", lc_doc_tilt_black_v),
                self.lc_doc_tilt_black.clone(),
                fs,
            ))
            .child(slider_row(
                "Tilt White-Point",
                format!("{:+.2}", lc_doc_tilt_white_v),
                self.lc_doc_tilt_white.clone(),
                fs,
            ))
            .child(
                div()
                    .flex()
                    .gap(px(12.0))
                    .child(sub_checkbox(
                        "Adjust BW",
                        lc_doc_adjust_bw,
                        fs,
                        cx,
                        |this| this.lc_doc_adjust_bw = !this.lc_doc_adjust_bw,
                    ))
                    .child(sub_checkbox(
                        "Adjust Gray",
                        lc_doc_adjust_xition,
                        fs,
                        cx,
                        |this| this.lc_doc_adjust_xition = !this.lc_doc_adjust_xition,
                    )),
            )
            .child(sub_checkbox(
                "Use Median Gray-Point",
                lc_doc_use_median,
                fs,
                cx,
                |this| this.lc_doc_use_median = !this.lc_doc_use_median,
            ));

        let lc_section = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(stage_header(
                "Local Contrast",
                self.lc_enabled,
                self.lc_expanded,
                fs,
                cx.listener(|this, _evt: &MouseDownEvent, _, cx| {
                    this.lc_enabled = !this.lc_enabled;
                    cx.emit(GpuPipelineControlsEvent::ParametersChanged);
                    cx.notify();
                }),
                cx.listener(|this, _evt: &MouseDownEvent, _, cx| {
                    this.lc_expanded = !this.lc_expanded;
                    cx.notify();
                }),
            ))
            .when(self.lc_expanded, |d| {
                d.child(slider_row(
                    "Radius",
                    size_readout("gpu-lc-radius", lc_radius_displayed, lc_radius_tooltip),
                    self.lc_radius.clone(),
                    fs,
                ))
                .child(slider_row(
                    "Strength",
                    format!("{:.2}", lc_strength_v),
                    self.lc_strength.clone(),
                    fs,
                ))
                .child(slider_row(
                    "Shadows",
                    format!("{:.2}", lc_shadows_v),
                    self.lc_shadows.clone(),
                    fs,
                ))
                .child(slider_row(
                    "Highlights",
                    format!("{:.2}", lc_highlights_v),
                    self.lc_highlights.clone(),
                    fs,
                ))
                .child(slider_row(
                    "Midpoint (BC pivot)",
                    format!("{:.2}", lc_midpoint_v),
                    self.lc_midpoint.clone(),
                    fs,
                ))
            });

        // --- Document Contrast section (own enable + own Region Size) ---
        let doc_section = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(stage_header(
                "Document Contrast",
                lc_doc_on,
                lc_doc_expanded,
                fs,
                cx.listener(|this, _evt: &MouseDownEvent, _, cx| {
                    this.lc_doc_enabled = !this.lc_doc_enabled;
                    cx.emit(GpuPipelineControlsEvent::ParametersChanged);
                    cx.notify();
                }),
                cx.listener(|this, _evt: &MouseDownEvent, _, cx| {
                    this.lc_doc_expanded = !this.lc_doc_expanded;
                    cx.notify();
                }),
            ))
            .children(lc_doc_expanded.then_some(doc_body));

        // --- BC section ---
        let bc_bright_v = self.bc_brightness.read(cx).value();
        let bc_cont_v = self.bc_contrast.read(cx).value();
        let bc_section = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(stage_header(
                "Global Contrast",
                self.bc_enabled,
                self.bc_expanded,
                fs,
                cx.listener(|this, _evt: &MouseDownEvent, _, cx| {
                    this.bc_enabled = !this.bc_enabled;
                    cx.emit(GpuPipelineControlsEvent::ParametersChanged);
                    cx.notify();
                }),
                cx.listener(|this, _evt: &MouseDownEvent, _, cx| {
                    this.bc_expanded = !this.bc_expanded;
                    cx.notify();
                }),
            ))
            .when(self.bc_expanded, |d| {
                d.child(slider_row(
                    "Brightness",
                    format!("{:+.2}", bc_bright_v),
                    self.bc_brightness.clone(),
                    fs,
                ))
                .child(slider_row(
                    "Contrast",
                    format!("{:+.2}", bc_cont_v),
                    self.bc_contrast.clone(),
                    fs,
                ))
            });

        // --- Vibrance section (with Saturation) ---
        let vib_v = self.vibrance_amount.read(cx).value();
        let sat_v = self.vibrance_saturation.read(cx).value();
        let vibrance_section = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(stage_header(
                "Vibrance",
                self.vibrance_enabled,
                self.vibrance_expanded,
                fs,
                cx.listener(|this, _evt: &MouseDownEvent, _, cx| {
                    this.vibrance_enabled = !this.vibrance_enabled;
                    cx.emit(GpuPipelineControlsEvent::ParametersChanged);
                    cx.notify();
                }),
                cx.listener(|this, _evt: &MouseDownEvent, _, cx| {
                    this.vibrance_expanded = !this.vibrance_expanded;
                    cx.notify();
                }),
            ))
            .when(self.vibrance_expanded, |d| {
                d.child(slider_row(
                    "Amount",
                    format!("{:+.2}", vib_v),
                    self.vibrance_amount.clone(),
                    fs,
                ))
                .child(slider_row(
                    "Saturation",
                    format!("{:+.2}", sat_v),
                    self.vibrance_saturation.clone(),
                    fs,
                ))
            });

        // --- Hue section ---
        let hue_v = self.hue_value.read(cx).value();
        let hue_section = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(stage_header(
                "Hue Rotation",
                self.hue_enabled,
                self.hue_expanded,
                fs,
                cx.listener(|this, _evt: &MouseDownEvent, _, cx| {
                    this.hue_enabled = !this.hue_enabled;
                    cx.emit(GpuPipelineControlsEvent::ParametersChanged);
                    cx.notify();
                }),
                cx.listener(|this, _evt: &MouseDownEvent, _, cx| {
                    this.hue_expanded = !this.hue_expanded;
                    cx.notify();
                }),
            ))
            .when(self.hue_expanded, |d| {
                let degrees = (hue_v - 0.5) * 360.0;
                d.child(slider_row(
                    "Hue",
                    format!("{:+.0}°", degrees),
                    self.hue_value.clone(),
                    fs,
                ))
            });

        // --- Equalize section ---
        let eq_v = self.equalize_amount.read(cx).value();
        let eq_shadow_v = self.equalize_shadows.read(cx).value();
        let eq_highlight_v = self.equalize_highlights.read(cx).value();
        let equalize_section = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(stage_header(
                "Equalize",
                self.equalize_enabled,
                self.equalize_expanded,
                fs,
                cx.listener(|this, _evt: &MouseDownEvent, _, cx| {
                    this.equalize_enabled = !this.equalize_enabled;
                    cx.emit(GpuPipelineControlsEvent::ParametersChanged);
                    cx.notify();
                }),
                cx.listener(|this, _evt: &MouseDownEvent, _, cx| {
                    this.equalize_expanded = !this.equalize_expanded;
                    cx.notify();
                }),
            ))
            .when(self.equalize_expanded, |d| {
                d.child(slider_row(
                    "Amount",
                    format!("{:.2}", eq_v),
                    self.equalize_amount.clone(),
                    fs,
                ))
                .child(slider_row(
                    "Shadows",
                    format!("{:.2}", eq_shadow_v),
                    self.equalize_shadows.clone(),
                    fs,
                ))
                .child(slider_row(
                    "Highlights",
                    format!("{:.2}", eq_highlight_v),
                    self.equalize_highlights.clone(),
                    fs,
                ))
            });

        // --- Reset row ---
        let reset_row = div().flex().justify_end().child(
            div()
                .id("gpu-reset")
                .px(px(10.0))
                .py(px(4.0))
                .border_1()
                .border_color(rgb(0x666666))
                .rounded(px(3.0))
                .cursor_pointer()
                .text_size(scaled_text_size(11.0, fs))
                .text_color(Colors::text())
                .child("Reset all")
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _evt: &MouseDownEvent, _, cx| this.reset_all(cx)),
                ),
        );

        // Outer flex container fills the window; the scrollable inner div
        // takes the remaining height (after the title) and scrolls when the
        // expanded sections overflow.
        div()
            .id("gpu-pipeline-root")
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .bg(Colors::background())
            .child(
                div()
                    .px(Spacing::lg())
                    .pt(Spacing::lg())
                    .pb(Spacing::sm())
                    .text_size(scaled_text_size(15.0, fs))
                    .text_color(Colors::text())
                    .font_weight(FontWeight::BOLD)
                    .child("GPU Pipeline"),
            )
            // The wrapper gives the scroll area the height left under the title;
            // by itself it takes the whole window's, and its end is cut off.
            .child(
                div().flex_1().min_h_0().child(
                    scrollable_vertical(
                        div()
                            .flex()
                            .flex_col()
                            .gap(Spacing::md())
                            .px(Spacing::lg())
                            .pb(Spacing::lg())
                            .child(sep())
                            .child(preset_section)
                            .child(sep())
                            .child(resize_section)
                            .child(sep())
                            .child(lc_section)
                            .child(sep())
                            .child(doc_section)
                            .child(sep())
                            .child(bc_section)
                            .child(sep())
                            .child(vibrance_section)
                            .child(sep())
                            .child(hue_section)
                            .child(sep())
                            .child(equalize_section)
                            .child(sep())
                            .child(reset_row),
                    )
                    .with_scroll_handle(self.scroll_handle.clone())
                    .id("gpu-pipeline-scroll"),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    // Not a glob, which would replace `test` with the attribute from GPUI.
    use super::{
        GpuPipelineControls, NOT_APPLIED, RESIZE_CHOICES, radius_displayed_to_t, radius_tooltip,
        region_tooltip,
    };
    use crate::gpu::{ResizeMode, UnifiedParams};
    use ccf_gpui_widgets::prelude::Slider;
    use gpui::{AppContext, Entity, TestAppContext};

    fn controls(cx: &mut TestAppContext) -> Entity<GpuPipelineControls> {
        cx.new(|cx| GpuPipelineControls::new(1.0, cx))
    }

    fn set(slider: &Entity<Slider>, value: f64, cx: &mut TestAppContext) {
        slider.update(cx, |s, cx| s.set_value(value, cx));
    }

    fn params(controls: &Entity<GpuPipelineControls>, cx: &mut TestAppContext) -> UnifiedParams {
        controls.read_with(cx, |c, cx| c.get_params(cx))
    }

    /// Slider values are `f64`, and Radius snaps to a step.
    fn assert_near(actual: f32, expected: f32, tolerance: f32) {
        assert!(
            (actual - expected).abs() <= tolerance,
            "{actual} is not within {tolerance} of {expected}"
        );
    }

    #[gpui::test]
    fn sliders_start_where_reset_all_puts_them(cx: &mut TestAppContext) {
        let controls = controls(cx);
        let values = |cx: &mut TestAppContext| {
            let preset = controls.read_with(cx, |c, cx| c.to_preset(cx));
            serde_json::to_value(preset).unwrap()
        };
        let initial = values(cx);
        controls.update(cx, |c, cx| c.reset_all(cx));
        let reset = values(cx);

        for (name, value) in reset.as_object().unwrap() {
            match (initial[name].as_f64(), value.as_f64()) {
                // Reset all snaps to the slider's step, at most 0.01.
                (Some(initial), Some(reset)) => assert!(
                    (initial - reset).abs() < 0.005,
                    "{name} starts at {initial}, but Reset all sets {reset}"
                ),
                _ => assert_eq!(&initial[name], value, "{name}"),
            }
        }
        assert_near(
            reset["lc_doc_tilt_black"].as_f64().unwrap() as f32,
            -0.20,
            1e-5,
        );
        assert_near(
            reset["lc_doc_tilt_white"].as_f64().unwrap() as f32,
            -0.05,
            1e-5,
        );
    }

    #[gpui::test]
    fn params_carry_source_pixels_at_every_resize(cx: &mut TestAppContext) {
        let controls = controls(cx);
        let (radius, region) = controls.update(cx, |c, _| {
            c.lc_enabled = true;
            c.lc_doc_enabled = true;
            c.image_dimensions = Some((1000, 800));
            (c.lc_radius.clone(), c.lc_doc_radius.clone())
        });
        set(&radius, radius_displayed_to_t(100.0).into(), cx);
        set(&region, radius_displayed_to_t(300.0).into(), cx);

        for factor in RESIZE_CHOICES {
            controls.update(cx, |c, _| c.resize_factor = factor);
            let params = params(&controls, cx);
            let lc = params.lc.unwrap();
            assert_near(params.resize_factor, factor, 0.0);
            assert_near(lc.radius, 100.0, 1.0);
            assert_near(lc.doc_radius, 300.0, 3.0);
        }
    }

    #[gpui::test]
    fn each_section_turns_on_only_its_own_effect(cx: &mut TestAppContext) {
        let controls = controls(cx);
        assert!(params(&controls, cx).is_identity());

        let sliders = controls.read_with(cx, |c, _| {
            [
                (c.lc_strength.clone(), 1.1),
                (c.lc_shadows.clone(), 0.2),
                (c.lc_highlights.clone(), 0.3),
            ]
        });
        for (slider, value) in &sliders {
            set(slider, *value, cx);
        }

        controls.update(cx, |c, _| c.lc_enabled = true);
        let lc = params(&controls, cx).lc.unwrap();
        assert!(!lc.doc_enabled);
        assert_near(lc.strength, 1.1, 1e-5);
        assert_near(lc.shadows, 0.2, 1e-5);
        assert_near(lc.highlights, 0.3, 1e-5);

        controls.update(cx, |c, _| {
            c.lc_enabled = false;
            c.lc_doc_enabled = true;
        });
        let lc = params(&controls, cx).lc.unwrap();
        assert!(lc.doc_enabled);
        assert_eq!((lc.strength, lc.shadows, lc.highlights), (0.0, 0.0, 0.0));

        controls.update(cx, |c, _| {
            c.lc_doc_enabled = false;
            c.hue_enabled = true;
        });
        let hue = controls.read_with(cx, |c, _| c.hue_value.clone());
        set(&hue, 0.75, cx);
        let params = params(&controls, cx);
        assert!(params.lc.is_none());
        assert_near(params.hue.unwrap().hue, 0.25, 1e-5);
    }

    #[gpui::test]
    fn radius_tooltip_adds_regions_only_when_they_are_used(cx: &mut TestAppContext) {
        let controls = controls(cx);
        let (shadows, highlights) = controls.update(cx, |c, _| {
            c.image_dimensions = Some((1000, 800));
            (c.lc_shadows.clone(), c.lc_highlights.clone())
        });
        let radius_text = |cx: &mut TestAppContext| {
            let (radius, region) = controls.read_with(cx, |c, cx| c.size_tooltips(Some(2.0), cx));
            assert!(region.starts_with("Actual regions:"), "{region}");
            assert!(radius.starts_with("120 px in the output"), "{radius}");
            radius
        };

        assert!(!radius_text(cx).contains("Actual regions:"));
        set(&shadows, 0.5, cx);
        assert!(radius_text(cx).contains("Actual regions:"));
        set(&shadows, 0.0, cx);
        set(&highlights, 0.5, cx);
        assert!(radius_text(cx).contains("Actual regions:"));
    }

    #[gpui::test]
    fn panel_says_so_when_nothing_is_applied(cx: &mut TestAppContext) {
        let controls = controls(cx);
        controls.update(cx, |c, _| c.image_dimensions = Some((1000, 800)));
        controls.read_with(cx, |c, cx| {
            assert_eq!(
                c.size_tooltips(None, cx),
                (NOT_APPLIED.into(), NOT_APPLIED.into())
            );
            assert_eq!(c.output_line_text(None).as_deref(), Some(NOT_APPLIED));
            assert_eq!(
                c.output_line_text(Some(2.0)).as_deref(),
                Some("→ 2000 × 1600 px (3.2 MP, 2.00×)")
            );
        });
    }

    #[gpui::test]
    fn an_image_over_the_gpu_limit_has_no_output_factor(cx: &mut TestAppContext) {
        let Some(ctx) = crate::gpu::device::get_context() else {
            eprintln!("[skip] no GPU adapter available");
            return;
        };
        let max = ctx.device.limits().max_texture_dimension_2d;
        let controls = controls(cx);
        let output_factor = |factor, width, cx: &mut TestAppContext| {
            controls.update(cx, |c, _| {
                c.resize_mode = ResizeMode::Factor;
                c.resize_factor = factor;
                c.image_dimensions = Some((width, 100));
                c.output_factor()
            })
        };
        assert_eq!(output_factor(2.0, max / 2, cx), Some(2.0));
        assert_eq!(output_factor(4.0, max / 2, cx), None);
        // The source must fit too, however small the output.
        assert_eq!(output_factor(0.25, max + 1, cx), None);
    }

    #[test]
    fn radius_tooltip_scales_with_the_resize() {
        assert_eq!(
            radius_tooltip(60.0, 2.0),
            "120 px in the output\n60 px in the source"
        );
    }

    #[test]
    fn region_tooltip_shows_the_regions_in_use() {
        // Set within the limits: ten regions by eight.
        assert_eq!(
            region_tooltip(100.0, (1000, 800), 2.0),
            "Actual regions:\n200 × 200 px in the output\n100 × 100 px in the source"
        );
        // Set too small for a large image, which has at most 16 per axis.
        assert_eq!(
            region_tooltip(60.0, (4000, 3200), 0.5),
            "Actual regions:\n125 × 100 px in the output\n250 × 200 px in the source"
        );
    }
}
