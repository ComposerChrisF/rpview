# The nearest-neighbor overlay can be one device pixel off at 175% display scale

**Severity:** low — a one-pixel strip at the right or bottom edge, or a slight blur, at some pan positions
**Type:** CODE bug (works around GPUI’s rounding)
**Where:** `src/components/image_viewer.rs`, `render_image`, where the overlay is placed
**Verified:** by reading and arithmetic only; not seen on a screen

## Description

The overlay is placed on whole device pixels so that GPUI’s bilinear sampler reproduces it exactly.  GPUI 0.2.2 divides by the scale factor in layout and multiplies by it again when painting, then takes the floor of the origin and the ceiling of the size (`paint_image` in `window.rs`).  In `f32`, `n / 1.75 * 1.75` is not always `n`.  For `n` from 1 to 7999, the floor is one too low for 265 values, and the ceiling one too high for 262.

So at 175%, an ordinary Windows display setting, the overlay can sit one pixel too far left or up, which can leave a strip of background at the right or bottom edge, or be stretched by one pixel, which blurs it slightly.  At 1, 1.25, 1.5, 2, 2.25, 2.5 and 3 no value is affected.

## Reproduction

On Windows at 175% scale: turn on nearest-neighbor zoom (`N`), magnify an image past the window, and drag it slowly while watching the right and bottom edges.

## Suggested Fix

Nudge the values given to GPUI so that the rounding cannot cross a whole number: a small fraction of a device pixel added to `left` and `top`, and taken off the width and height.  Pin it with a test that does GPUI’s arithmetic for every `n` at each common scale.

## Why This Fix

The floor and the ceiling then land on the intended pixel whichever way `f32` rounds, and nothing changes at the scales that are exact.
