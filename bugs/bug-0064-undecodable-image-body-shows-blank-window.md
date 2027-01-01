# An image whose header reads but whose pixels do not decode shows a blank window instead of the error overlay

**Severity:** medium — a corrupt file, or an intact one too large to decode, looks like an empty image, with no message
**Type:** CODE bug
**Where:** `src/utils/image_loader.rs` (`load_image_async` checks only `get_image_dimensions` before reporting `Success`); `src/components/image_viewer.rs` (`render_image`: the main `img()` element has no fallback, and the viewer never learns that the decode failed)
**Verified:** the control flow was read in rpview and in GPUI 0.2.2 (`src/elements/img.rs`); the two decode results below come from a probe against the `image` crate, run by the reviewer on 28-Dec-2026.  The blank window itself was not observed in a running rpview.

## Description

The background loader decides an image is good from its header alone: `get_image_dimensions` reads the dimensions and never decodes the pixels.  A file whose header is intact and whose body is truncated or corrupt is therefore reported as `LoaderMessage::Success`, and the viewer installs it as the current image.

The pixels are decoded later, by GPUI, when the `img()` element is drawn: by GPUI’s own path loader for most formats, and by rpview’s `DecodedImageAsset` for TGA and HEIC.  When that decode fails, the element draws nothing.  GPUI draws a fallback element only when one was set with `with_fallback`, and rpview sets none.  The error goes to `log::error!`, and rpview installs no logger.  The user sees the background color and nothing else.

**TGA and HEIC no longer do this** (since HEIC support was added): `render_image` asks for their `DecodedImageAsset` itself, and shows its error in `ErrorDisplay`.  The formats GPUI loads remain.

`docs/TROUBLESHOOTING.md` promises otherwise: “Corrupt image file — try opening the file in another viewer.  rpview shows an error overlay for files it can’t decode.”  The overlay appears only when the header itself is unreadable.

It was found during the review of the change that added TGA support, which did not introduce it.

**Which files reach it** depends on how the `image` crate treats each format.  The reviewer’s probe (28-Dec-2026, a 200×200 image cut to half its bytes; `image` 0.25.9 and 0.25.10 gave the same results) gave:

- PNG, BMP, GIF, WebP, and ICO as the `image` crate writes it (a PNG-encoded entry): dimensions read, decode fails.  These show the blank window.
- TGA: dimensions read, decode fails.  This showed the blank window too, and now shows the error.
- TIFF, as the `image` crate writes it: the dimensions already fail, so the overlay appears.
- JPEG: dimensions read and the decode _succeeds_, giving a partly filled picture with no error.  Neither fix below reports such a file; whether it should be reported at all is a separate question.
- An ICO with BMP-encoded entries was not tried, and SVG takes another path.

**An intact file can reach it too.**  The `image` crate’s decode refuses to allocate more than 512 MiB by default (`max_alloc` in its `src/io/limits.rs`), a limit reading the dimensions does not apply.  A sound 12000×12000 32-bit image needs 576,000,000 bytes: under rpview’s 17000-pixel limit, so it is let through, and over the decode’s, so nothing is drawn.  The reviewer’s probe (29-Dec-2026, `image` 0.25.9, a valid RLE TGA of that size) gave dimensions `Ok((12000, 12000))` and decode `Err(Limits(InsufficientMemory))`.  GPUI’s own loader decodes still images under the same default.  The fix’s message must not call such a file corrupt.

A later `image` will add a case: 0.25.9 refuses every planar (`PlanarConfiguration = 2`) TIFF when reading its header, so rpview shows the overlay, while 0.25.10 reads the header of a planar CMYK TIFF and fails only in the decode, which is the blank window.

## Reproduction

A probe against the `image` crate, using the two calls rpview makes:

- a PNG cut to half its length: dimensions `Ok((200, 200))`, decode `Err(UnexpectedEof)`;
- a 32-bit TGA cut short: dimensions `Ok((4, 4))`, decode `Err(UnexpectedEof)`.

Manual: save any PNG, truncate it to half its size (`head -c`), and open it with `rpview`.  Expected: the error overlay.  Actual: a blank window.

A Rust test, for fix 2 below only: write a valid PNG to a temp file, truncate it, and assert that the load does not come back as `LoaderMessage::Success`.  It fails today.  Under fix 1 the loader still reports `Success`, so this test would keep failing; fix 1 is checked in the viewer instead, by whether the fallback element is drawn for such a file.

## Suggested Fix

Either of these; the first is smaller.

1. **Report the failure where it happens.**  Give the main `img()` element a fallback (`with_fallback`) that draws the existing `ErrorDisplay`, so a failed decode is shown whichever loader ran it.
2. **Decode before reporting success.**  Have `load_image_async` decode the image, not only read its dimensions, and send `LoaderMessage::Error` when that fails.  This costs a second full decode per image unless the decoded pixels are then handed to the viewer.

## Why the Code Is at Fault, Not the Doc

The troubleshooting text describes the behavior a user needs: a corrupt file should say so.  A blank window is indistinguishable from a fully transparent image.
