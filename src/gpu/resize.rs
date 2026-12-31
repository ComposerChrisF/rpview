//! How the pipeline's resize factor is chosen, and the size it produces.

use serde::{Deserialize, Serialize};

/// Which control decides the resize factor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResizeMode {
    /// The same fixed factor for every image.
    #[default]
    Factor,
    /// Whatever factor brings each image to the target size, as far as the
    /// [`ResizeBound`] allows.
    Target(ResizeTarget),
}

/// Which images a target size changes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResizeBound {
    /// Enlarge smaller images; leave larger ones alone.
    #[default]
    AtLeast,
    /// Enlarge smaller images and shrink larger ones.
    Exactly,
    /// Shrink larger images; leave smaller ones alone.
    AtMost,
}

impl ResizeBound {
    pub fn label(self) -> &'static str {
        match self {
            Self::AtLeast => "At least",
            Self::Exactly => "Exactly",
            Self::AtMost => "At most",
        }
    }

    /// The bound that follows this one when the toggle is clicked.
    pub fn next(self) -> Self {
        match self {
            Self::AtLeast => Self::Exactly,
            Self::Exactly => Self::AtMost,
            Self::AtMost => Self::AtLeast,
        }
    }
}

/// A target output size, by pixel count: "4K" is as many pixels as a
/// 4096 × 4096 square, whatever the image's shape.  Counting pixels rather
/// than measuring the longer side gives a panorama and a square the same
/// amount of detail, and the same GPU cost.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResizeTarget {
    #[serde(rename = "1K")]
    K1,
    #[serde(rename = "2K")]
    K2,
    #[serde(rename = "4K")]
    K4,
    #[serde(rename = "8K")]
    K8,
}

impl ResizeTarget {
    pub const ALL: [Self; 4] = [Self::K1, Self::K2, Self::K4, Self::K8];

    pub fn label(self) -> &'static str {
        match self {
            Self::K1 => "1K",
            Self::K2 => "2K",
            Self::K4 => "4K",
            Self::K8 => "8K",
        }
    }

    /// Side of the square that has this target's pixel count.
    fn side(self) -> f64 {
        match self {
            Self::K1 => 1024.0,
            Self::K2 => 2048.0,
            Self::K4 => 4096.0,
            Self::K8 => 8192.0,
        }
    }

    /// Factor that brings a `width × height` image to this target, or 1.0 when
    /// `bound` leaves an image of that size alone.  When `max_dim` (the GPU's texture limit) is given, the factor is
    /// held back so the longer side stays within it: a long panorama then
    /// lands under the target instead of failing.
    pub fn factor_for(
        self,
        bound: ResizeBound,
        width: u32,
        height: u32,
        max_dim: Option<u32>,
    ) -> f32 {
        let (w, h) = (f64::from(width.max(1)), f64::from(height.max(1)));
        let exact = self.side() / (w * h).sqrt();
        let factor = match bound {
            ResizeBound::AtLeast => exact.max(1.0),
            ResizeBound::Exactly => exact,
            ResizeBound::AtMost => exact.min(1.0),
        };
        let limit = max_dim.map_or(f64::INFINITY, |max| f64::from(max) / w.max(h));
        factor.min(limit) as f32
    }
}

/// Whether `factor` is far enough from 1× to resize at all.
pub fn is_resize(factor: f32) -> bool {
    (factor - 1.0).abs() >= 0.001
}

/// Output dimensions of a `width × height` image at `factor`.
pub fn output_dimensions(width: u32, height: u32, factor: f32) -> (u32, u32) {
    if !is_resize(factor) {
        return (width, height);
    }
    let scale = |side: u32| ((side as f32) * factor).round().max(1.0) as u32;
    (scale(width), scale(height))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAX_DIM: u32 = 16384;

    fn output(target: ResizeTarget, w: u32, h: u32) -> (u32, u32) {
        output_bounded(target, ResizeBound::Exactly, w, h)
    }

    fn output_bounded(target: ResizeTarget, bound: ResizeBound, w: u32, h: u32) -> (u32, u32) {
        output_dimensions(w, h, target.factor_for(bound, w, h, Some(MAX_DIM)))
    }

    #[test]
    fn at_least_only_enlarges() {
        let output = |w, h| output_bounded(ResizeTarget::K4, ResizeBound::AtLeast, w, h);
        assert_eq!(output(1024, 1024), (4096, 4096));
        assert_eq!(output(4096, 4096), (4096, 4096));
        assert_eq!(output(8192, 5464), (8192, 5464));
    }

    #[test]
    fn at_most_only_shrinks() {
        let output = |w, h| output_bounded(ResizeTarget::K4, ResizeBound::AtMost, w, h);
        assert_eq!(output(1920, 1080), (1920, 1080));
        assert_eq!(output(4096, 4096), (4096, 4096));
        assert_eq!(output(8192, 8192), (4096, 4096));
    }

    #[test]
    fn at_least_stops_at_the_gpu_limit() {
        assert_eq!(
            output_bounded(ResizeTarget::K8, ResizeBound::AtLeast, 10_000, 500),
            (MAX_DIM, 819)
        );
    }

    #[test]
    fn toggle_starts_at_least_and_visits_every_bound() {
        let first = ResizeBound::default();
        assert_eq!(first, ResizeBound::AtLeast);
        assert_eq!(first.next(), ResizeBound::Exactly);
        assert_eq!(first.next().next(), ResizeBound::AtMost);
        assert_eq!(first.next().next().next(), first);
    }

    #[test]
    fn one_target_enlarges_small_images_and_shrinks_large_ones() {
        assert_eq!(output(ResizeTarget::K4, 1024, 1024), (4096, 4096));
        assert_eq!(output(ResizeTarget::K4, 2048, 2048), (4096, 4096));
        assert_eq!(output(ResizeTarget::K4, 4096, 4096), (4096, 4096));
        assert_eq!(output(ResizeTarget::K4, 8192, 8192), (4096, 4096));
    }

    #[test]
    fn target_is_a_pixel_count_that_keeps_the_aspect_ratio() {
        for target in ResizeTarget::ALL {
            let goal = target.side() * target.side();
            for (w, h) in [(1920, 1080), (1080, 1920), (6000, 4000), (3000, 1000)] {
                let (ow, oh) = output(target, w, h);
                let pixels = f64::from(ow) * f64::from(oh);
                assert!(
                    (pixels / goal - 1.0).abs() < 0.002,
                    "{target:?} {w}x{h} -> {ow}x{oh}"
                );
                let aspect = f64::from(ow) / f64::from(oh);
                let source_aspect = f64::from(w) / f64::from(h);
                assert!((aspect / source_aspect - 1.0).abs() < 0.002);
            }
        }
    }

    #[test]
    fn long_panorama_stops_at_the_gpu_limit() {
        assert_eq!(output(ResizeTarget::K8, 10_000, 500), (MAX_DIM, 819));
        assert_eq!(output(ResizeTarget::K8, 500, 10_000), (819, MAX_DIM));
    }

    #[test]
    fn output_never_exceeds_the_gpu_limit() {
        for long in (100..20_000).step_by(37) {
            let (w, h) = output(ResizeTarget::K8, long, 50);
            assert!(w <= MAX_DIM && h <= MAX_DIM, "{long}x50 -> {w}x{h}");
        }
    }

    #[test]
    fn factor_within_tolerance_of_one_keeps_the_source_size() {
        assert_eq!(output_dimensions(4098, 4096, 0.9998), (4098, 4096));
    }

    #[test]
    fn mode_round_trips_through_json() {
        for mode in [ResizeMode::Factor, ResizeMode::Target(ResizeTarget::K8)] {
            let json = serde_json::to_string(&mode).unwrap();
            assert_eq!(serde_json::from_str::<ResizeMode>(&json).unwrap(), mode);
        }
    }
}
