# Plan: Capture rpview’s Own Windows From the Command Line

## Problem

An agent that changes rpview’s interface cannot see the result.  macOS requires the Screen Recording permission to capture another app’s window, and the Accessibility permission to click in one.  Chris cannot grant those to agent sessions (30-Dec-2026).

## Proposed Change

rpview captures its own windows, which needs neither permission.  A command-line option takes a short list of steps, runs them in order, writes PNG files, and quits:

- open the GPU Pipeline, Filter, or Settings window;
- go to the next or previous image;
- click at a point in a window;
- wait until loading and GPU work have finished;
- save a window as a PNG at a given path;
- print the current image’s size and its processed size.

It should run with a settings folder given on the command line, so that a capture never changes Chris’s settings or presets.

## Implementation Notes

- `plan-0004/probe.rs` is the prototype that produced the captures for the GPU target sizes.  It was compiled into a throwaway copy, called from `main.rs` just before the global action handlers are registered.
- Capture is `CGWindowListCreateImage` on the window’s own number.  Apple has marked it obsolete, so check for a replacement that still needs no permission.  Windows needs its own method.
- Clicks are `NSEvent`s posted to the app’s own queue.  GPUI’s `Window::dispatch_event` cannot be called from outside the crate, because its return type is private.
- The prototype waits fixed times.  In a debug build a 45-megapixel image was not ready after six seconds, so the real option must wait for completion instead.
- Clicking by coordinates breaks whenever the layout moves.  Naming the button would be sturdier.
- A missing output folder is exit 1, never created.

## Why Not a Workaround

The prototype needs a patched copy of the source for every use.  Every change to the interface will want this again.
