# `rpview photo.png` fails when the file is in the current folder

**Severity:** medium — the most ordinary command line for one file does not work, and the error names no path
**Type:** CODE bug
**Where:** `src/utils/file_scanner.rs`, `path.parent()` ahead of `scan_directory(parent_dir)`
**Verified:** run on 1-Jan-2027 with a debug build of 0.35.0

## Description

Opening one file also scans its folder, which the code finds with `Path::parent`.  For a bare file name that gives `Some("")`, not `None`, so the “no parent directory” error is skipped and the empty path is read as a folder.  That fails with “No such file or directory”, although the file exists.

## Reproduction

In a folder that holds `big.png`:

- `rpview big.png` → `Error: I/O error: No such file or directory (os error 2)`, and it exits.
- `rpview ./big.png` → opens.

As a test: with the current folder set to one holding an image, call the scan with `Path::new("a.png")` and expect one image.

## Suggested Fix

Treat an empty parent as `.`.

## Why This Fix

An empty parent means the current folder, by the definition of a relative path.  It is the one relative form that fails: any path with a folder in it already works.
