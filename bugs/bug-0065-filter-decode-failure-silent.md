# Filters do nothing, silently, when the image file can no longer be read

**Severity:** low — the sliders move and the picture does not change, with no reason given
**Type:** CODE bug
**Where:** `src/components/image_viewer.rs`, `update_filtered_cache` (the `load_image` error arm → `debug_eprintln!`, which release builds compile out)
**Verified:** read directly; found while fixing the same fault in the GPU pipeline (bug-0013)

## Description

The first filter applied to an image reads and decodes the file again.  If that fails, for example because the file was deleted or its disk was unmounted while the image was on screen, the function returns without a word.  The error is printed only in debug builds.

## Reproduction

Open an image, delete its file in the Finder, then move Brightness in the Filter window → nothing changes, and nothing is reported.

## Suggested Fix

Report it as the GPU pipeline does: keep the error on the viewer for `App::render` to show as a toast.  `gpu_error` is the pattern, including the rule that it waits for a toast already on screen.

## Why This Fix

The user learns that the file is gone, which is the thing they can act on, through a path that already exists.
