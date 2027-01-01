use super::image_state::{FilterSettings, ImageState};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Sort mode for image list
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum SortMode {
    /// Alphabetical (case-insensitive)
    #[default]
    Alphabetical,

    /// Modified date (newest first)
    ModifiedDate,

    /// Group by image type, then alphabetical within each type
    TypeAlpha,

    /// Group by image type, then modified date (newest first) within each type
    TypeModified,
}

impl SortMode {
    /// Short label for window title template `{sm}` — e.g. "A", "M", "TA", "TM"
    pub fn short_label(self) -> &'static str {
        match self {
            SortMode::Alphabetical => "A",
            SortMode::ModifiedDate => "M",
            SortMode::TypeAlpha => "TA",
            SortMode::TypeModified => "TM",
        }
    }

    /// Long label for window title template `{sortmode}`
    pub fn long_label(self) -> &'static str {
        match self {
            SortMode::Alphabetical => "alphabetical",
            SortMode::ModifiedDate => "modified",
            SortMode::TypeAlpha => "type+alphabetical",
            SortMode::TypeModified => "type+modified",
        }
    }
}

/// Image type grouping used as the primary key for composite sort modes.
/// Variants are ordered alphabetically by extension, with JPG/JPEG merged
/// into `Jpeg` and TIF/TIFF merged into `Tiff` so synonym extensions group
/// together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ImageTypeGroup {
    Bmp,
    Gif,
    Heic,
    Ico,
    Jpeg,
    Png,
    Svg,
    Tga,
    Tiff,
    Webp,
    Other,
}

impl ImageTypeGroup {
    /// Display name, e.g. "JPEG" (covering both .jpg and .jpeg).
    pub fn label(self) -> &'static str {
        match self {
            ImageTypeGroup::Bmp => "BMP",
            ImageTypeGroup::Gif => "GIF",
            ImageTypeGroup::Heic => "HEIC",
            ImageTypeGroup::Ico => "ICO",
            ImageTypeGroup::Jpeg => "JPEG",
            ImageTypeGroup::Png => "PNG",
            ImageTypeGroup::Svg => "SVG",
            ImageTypeGroup::Tga => "TGA",
            ImageTypeGroup::Tiff => "TIFF",
            ImageTypeGroup::Webp => "WEBP",
            ImageTypeGroup::Other => "Other",
        }
    }
}

/// Classify a path into an ImageTypeGroup by its file extension (case-insensitive).
pub fn image_type_group(path: &Path) -> ImageTypeGroup {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());
    match ext.as_deref() {
        Some("bmp") => ImageTypeGroup::Bmp,
        Some("gif") => ImageTypeGroup::Gif,
        Some("heic") | Some("heif") | Some("hif") => ImageTypeGroup::Heic,
        Some("ico") => ImageTypeGroup::Ico,
        Some("jpg") | Some("jpeg") => ImageTypeGroup::Jpeg,
        Some("png") => ImageTypeGroup::Png,
        Some("svg") => ImageTypeGroup::Svg,
        Some("tga") => ImageTypeGroup::Tga,
        Some("tif") | Some("tiff") => ImageTypeGroup::Tiff,
        Some("webp") => ImageTypeGroup::Webp,
        _ => ImageTypeGroup::Other,
    }
}

/// Application-wide state
#[derive(Debug, Clone)]
pub struct AppState {
    /// The navigable image list: every image in `all_image_paths` when the
    /// type filter is off, or only those of the filter's type when it is on.
    /// `current_index`, navigation, and the window-title counter all work on
    /// this list.
    pub image_paths: Vec<PathBuf>,

    /// Every image in the current set, in sort order, ignoring the type filter.
    /// `image_paths` is derived from it.  Replace both together through
    /// `set_image_paths`, never by assigning `image_paths` directly.
    pub all_image_paths: Vec<PathBuf>,

    /// Type filter: `Some(group)` limits `image_paths` to that type.
    pub type_filter: Option<ImageTypeGroup>,

    /// Current image index
    pub current_index: usize,

    /// Current sort mode
    pub sort_mode: SortMode,

    /// Cache of per-image states.  Capped at `max_cache_size` entries; on
    /// overflow, the entry with the oldest `last_accessed` timestamp is
    /// dropped.  Eviction is O(n) per insert (linear scan over the map),
    /// which is acceptable for the default cap of 1000.  If the cap grows
    /// substantially, replace with `lru::LruCache` or an `IndexMap` to
    /// restore O(1) eviction.
    pub image_states: HashMap<PathBuf, ImageState>,

    /// Maximum cache size
    pub max_cache_size: usize,
}

impl AppState {
    /// Create a new AppState
    pub fn new(image_paths: Vec<PathBuf>) -> Self {
        Self::new_with_index(image_paths, 0)
    }

    /// Create a new AppState with a specific starting index
    pub fn new_with_index(image_paths: Vec<PathBuf>, start_index: usize) -> Self {
        let current_index = if start_index < image_paths.len() {
            start_index
        } else {
            0
        };

        Self {
            all_image_paths: image_paths.clone(),
            image_paths,
            type_filter: None,
            current_index,
            sort_mode: SortMode::default(),
            image_states: HashMap::new(),
            max_cache_size: 1000,
        }
    }

    /// Create a new AppState with settings
    ///
    /// `start_path` optionally specifies which image to show first (e.g. when
    /// the user launched with a specific file).  The list is sorted according to
    /// `default_sort_mode` and then `current_index` is set to that path's
    /// position in the sorted list (or 0 if not found / not provided).
    pub fn new_with_settings(
        image_paths: Vec<PathBuf>,
        start_path: Option<PathBuf>,
        default_sort_mode: SortMode,
        cache_size: usize,
    ) -> Self {
        let mut state = Self {
            all_image_paths: image_paths.clone(),
            image_paths,
            type_filter: None,
            current_index: 0,
            sort_mode: default_sort_mode,
            image_states: HashMap::new(),
            max_cache_size: cache_size,
        };

        // Sort images according to the default sort mode
        state.sort_images();

        // Find the requested start image in the now-sorted list
        if let Some(path) = start_path
            && let Some(idx) = state.image_paths.iter().position(|p| p == &path)
        {
            state.current_index = idx;
        }

        state
    }

    /// Get the current image path
    pub fn current_image(&self) -> Option<&PathBuf> {
        self.image_paths.get(self.current_index)
    }

    /// Get the next image path (for preloading)
    pub fn next_image_path(&self) -> Option<&PathBuf> {
        if self.image_paths.is_empty() {
            return None;
        }
        let next_index = (self.current_index + 1) % self.image_paths.len();
        self.image_paths.get(next_index)
    }

    /// Get the previous image path (for preloading)
    pub fn previous_image_path(&self) -> Option<&PathBuf> {
        if self.image_paths.is_empty() {
            return None;
        }
        let prev_index = if self.current_index == 0 {
            self.image_paths.len() - 1
        } else {
            self.current_index - 1
        };
        self.image_paths.get(prev_index)
    }

    /// Navigate to the next image
    #[allow(dead_code)]
    pub fn next_image(&mut self) {
        self.next_image_with_wrap(true);
    }

    /// Navigate to the next image with optional wrapping
    pub fn next_image_with_wrap(&mut self, wrap: bool) {
        if !self.image_paths.is_empty() {
            if self.current_index + 1 < self.image_paths.len() {
                self.current_index += 1;
            } else if wrap {
                self.current_index = 0;
            }
            // If not wrapping and at end, stay at current position
        }
    }

    /// Navigate to the previous image
    #[allow(dead_code)]
    pub fn previous_image(&mut self) {
        self.previous_image_with_wrap(true);
    }

    /// Navigate to the previous image with optional wrapping
    pub fn previous_image_with_wrap(&mut self, wrap: bool) {
        if !self.image_paths.is_empty() {
            if self.current_index > 0 {
                self.current_index -= 1;
            } else if wrap {
                self.current_index = self.image_paths.len() - 1;
            }
            // If not wrapping and at start, stay at current position
        }
    }

    /// Get the state for the current image, creating a default if it doesn't exist
    pub fn get_current_state(&mut self, default_filters: FilterSettings) -> ImageState {
        if let Some(path) = self.current_image() {
            let state = self
                .image_states
                .entry(path.clone())
                .or_insert_with(|| ImageState::new_with_filter_defaults(default_filters));
            state.last_accessed = Instant::now();
            state.clone()
        } else {
            ImageState::new_with_filter_defaults(default_filters)
        }
    }

    /// Save the state for the current image
    pub fn save_current_state(&mut self, mut state: ImageState) {
        if let Some(path) = self.current_image().cloned() {
            // Only evict when inserting a *new* key and cache is full
            if !self.image_states.contains_key(&path)
                && self.image_states.len() >= self.max_cache_size
            {
                self.evict_oldest_state();
            }

            state.last_accessed = Instant::now();
            self.image_states.insert(path, state);
        }
    }

    /// Evict the oldest (least recently accessed) state from cache
    fn evict_oldest_state(&mut self) {
        if let Some(oldest_path) = self
            .image_states
            .iter()
            .min_by_key(|(_, state)| state.last_accessed)
            .map(|(path, _)| path.clone())
        {
            self.image_states.remove(&oldest_path);
        }
    }

    /// Remove the current image from the list and adjust index.
    /// Returns the removed path, or None if the list is empty.
    pub fn remove_current_image(&mut self) -> Option<PathBuf> {
        if self.image_paths.is_empty() {
            return None;
        }
        let removed = self.image_paths.remove(self.current_index);
        self.all_image_paths.retain(|p| p != &removed);
        self.image_states.remove(&removed);
        // The last image of the filtered type is gone: drop the filter rather
        // than show an empty viewer while other images remain.
        if self.image_paths.is_empty() && self.type_filter.is_some() {
            self.type_filter = None;
            self.image_paths = self.all_image_paths.clone();
        }
        if !self.image_paths.is_empty() && self.current_index >= self.image_paths.len() {
            self.current_index = self.image_paths.len() - 1;
        }
        Some(removed)
    }

    /// Set the sort mode and re-sort the image list
    pub fn set_sort_mode(&mut self, mode: SortMode) {
        if self.sort_mode != mode {
            self.sort_mode = mode;
            self.sort_images();
        }
    }

    /// Replace the image set and show `paths[start_index]`.  Re-sorts by the
    /// active sort mode.  A type filter that is on stays on, re-anchored to
    /// the type of the image now shown.
    pub fn set_image_paths(&mut self, paths: Vec<PathBuf>, start_index: usize) {
        let start = paths.get(start_index).cloned();
        if self.type_filter.is_some() {
            self.type_filter = start.as_deref().map(image_type_group);
        }
        self.all_image_paths = paths;
        self.image_paths.clone_from(&self.all_image_paths);
        self.current_index = 0;
        self.sort_images();
        if let Some(path) = start
            && let Some(idx) = self.image_paths.iter().position(|p| p == &path)
        {
            self.current_index = idx;
        }
    }

    /// Toggle the type filter.  On, it limits navigation to images of the same
    /// type as the one shown (JPG/JPEG and TIF/TIFF count as one type); off,
    /// every image is navigable again.  The shown image stays shown.  With no
    /// image shown there is no type to filter by, so it stays off.
    pub fn toggle_type_filter(&mut self) {
        self.type_filter = match self.type_filter {
            Some(_) => None,
            None => self.current_image().map(|p| image_type_group(p)),
        };
        self.apply_type_filter();
    }

    /// Rebuild `image_paths` from `all_image_paths` and the type filter,
    /// keeping `current_index` on the image that was shown.
    fn apply_type_filter(&mut self) {
        let current_path = self.current_image().cloned();
        self.image_paths = match self.type_filter {
            Some(group) => self
                .all_image_paths
                .iter()
                .filter(|p| image_type_group(p) == group)
                .cloned()
                .collect(),
            None => self.all_image_paths.clone(),
        };
        self.current_index = current_path
            .and_then(|path| self.image_paths.iter().position(|p| p == &path))
            .unwrap_or(0);
    }

    /// Sort the image list according to the current sort mode,
    /// preserving the currently-viewed image across the reorder.
    pub(crate) fn sort_images(&mut self) {
        let paths = &mut self.all_image_paths;
        match self.sort_mode {
            SortMode::Alphabetical => {
                paths.sort_by_cached_key(|p| p.to_string_lossy().to_lowercase());
            }
            SortMode::ModifiedDate => {
                use std::cmp::Reverse;
                paths.sort_by_cached_key(|p| {
                    Reverse(std::fs::metadata(p).and_then(|m| m.modified()).ok())
                });
            }
            SortMode::TypeAlpha => {
                paths.sort_by_cached_key(|p| {
                    (image_type_group(p), p.to_string_lossy().to_lowercase())
                });
            }
            SortMode::TypeModified => {
                use std::cmp::Reverse;
                paths.sort_by_cached_key(|p| {
                    (
                        image_type_group(p),
                        Reverse(std::fs::metadata(p).and_then(|m| m.modified()).ok()),
                    )
                });
            }
        }

        // Derive the navigable list from the sorted set; this also restores
        // current_index to the same image after reordering.
        self.apply_type_filter();
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Test constants
    const DEFAULT_CACHE_SIZE: usize = 1000;
    const SMALL_CACHE_SIZE: usize = 2;

    #[test]
    fn test_image_type_group_jpg_jpeg_merge() {
        assert_eq!(
            image_type_group(Path::new("a.jpg")),
            image_type_group(Path::new("a.jpeg"))
        );
        assert_eq!(
            image_type_group(Path::new("a.tif")),
            image_type_group(Path::new("a.tiff"))
        );
    }

    #[test]
    fn test_image_type_group_tga() {
        assert_eq!(image_type_group(Path::new("a.tga")), ImageTypeGroup::Tga);
        assert_eq!(image_type_group(Path::new("A.TGA")), ImageTypeGroup::Tga);
        assert_eq!(ImageTypeGroup::Tga.label(), "TGA");
    }

    #[test]
    fn test_image_type_group_heic() {
        for name in ["a.heic", "A.HEIC", "a.heif", "a.hif"] {
            assert_eq!(image_type_group(Path::new(name)), ImageTypeGroup::Heic);
        }
        assert_eq!(ImageTypeGroup::Heic.label(), "HEIC");
    }

    #[test]
    fn test_image_type_group_order() {
        // Alphabetical by extension with JPG/JPEG merged into Jpeg slot
        // and TIF/TIFF merged into Tiff slot.
        assert!(ImageTypeGroup::Bmp < ImageTypeGroup::Gif);
        assert!(ImageTypeGroup::Gif < ImageTypeGroup::Heic);
        assert!(ImageTypeGroup::Heic < ImageTypeGroup::Ico);
        assert!(ImageTypeGroup::Ico < ImageTypeGroup::Jpeg);
        assert!(ImageTypeGroup::Jpeg < ImageTypeGroup::Png);
        assert!(ImageTypeGroup::Png < ImageTypeGroup::Svg);
        assert!(ImageTypeGroup::Svg < ImageTypeGroup::Tga);
        assert!(ImageTypeGroup::Tga < ImageTypeGroup::Tiff);
        assert!(ImageTypeGroup::Tiff < ImageTypeGroup::Webp);
    }

    #[test]
    fn test_type_alpha_sort_groups_by_type_then_alpha() {
        let paths = vec![
            PathBuf::from("zeta.png"),
            PathBuf::from("alpha.gif"),
            PathBuf::from("beta.jpeg"),
            PathBuf::from("delta.jpg"),
            PathBuf::from("gamma.bmp"),
        ];
        let mut state = AppState::new(paths);
        state.set_sort_mode(SortMode::TypeAlpha);
        let order: Vec<_> = state
            .image_paths
            .iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect();
        // Expected: BMP → GIF → JPEG (jpeg and jpg merged, alphabetical within) → PNG
        assert_eq!(
            order,
            vec![
                "gamma.bmp".to_string(),
                "alpha.gif".to_string(),
                "beta.jpeg".to_string(),
                "delta.jpg".to_string(),
                "zeta.png".to_string(),
            ]
        );
    }

    #[test]
    fn test_sort_mode_default() {
        // Arrange & Act
        let mode = SortMode::default();

        // Assert - default should be Alphabetical (via derive(Default) with #[default])
        assert_eq!(mode, SortMode::Alphabetical);
    }

    #[test]
    fn test_app_state_new_uses_default_sort_mode() {
        // Arrange & Act
        let state = AppState::new(Vec::new());

        // Assert
        assert_eq!(state.sort_mode, SortMode::default());
        assert_eq!(state.sort_mode, SortMode::Alphabetical);
    }

    #[test]
    fn test_app_state_new_with_settings() {
        // Arrange
        let paths = vec![PathBuf::from("zebra.png"), PathBuf::from("apple.jpg")];

        // Act
        let state = AppState::new_with_settings(paths, None, SortMode::Alphabetical, 500);

        // Assert
        assert_eq!(state.max_cache_size, 500);
        assert_eq!(state.sort_mode, SortMode::Alphabetical);
        // Images should be sorted alphabetically
        assert_eq!(
            state.image_paths[0].file_name().unwrap().to_string_lossy(),
            "apple.jpg"
        );
    }

    #[test]
    fn test_app_state_new_with_settings_modified_date() {
        // Arrange
        let paths = vec![PathBuf::from("test.png")];

        // Act
        let state =
            AppState::new_with_settings(paths, None, SortMode::ModifiedDate, DEFAULT_CACHE_SIZE);

        // Assert
        assert_eq!(state.sort_mode, SortMode::ModifiedDate);
    }

    #[test]
    fn test_sort_modified_date_with_real_files() {
        use std::fs;
        use std::time::{Duration, SystemTime};

        // Arrange — create real temp files with distinct modification times
        let dir = tempfile::tempdir().unwrap();

        // Create files in alphabetical order but with reverse mtime order:
        //   alpha.txt  — oldest
        //   beta.txt   — middle
        //   gamma.txt  — newest
        let alpha = dir.path().join("alpha.txt");
        let beta = dir.path().join("beta.txt");
        let gamma = dir.path().join("gamma.txt");

        fs::write(&alpha, "a").unwrap();
        fs::write(&beta, "b").unwrap();
        fs::write(&gamma, "c").unwrap();

        // Set explicit modification times so the test is deterministic
        let now = SystemTime::now();
        filetime::set_file_mtime(
            &alpha,
            filetime::FileTime::from_system_time(now - Duration::from_secs(200)),
        )
        .unwrap();
        filetime::set_file_mtime(
            &beta,
            filetime::FileTime::from_system_time(now - Duration::from_secs(100)),
        )
        .unwrap();
        filetime::set_file_mtime(&gamma, filetime::FileTime::from_system_time(now)).unwrap();

        // Feed paths in alphabetical order
        let paths = vec![alpha.clone(), beta.clone(), gamma.clone()];

        // Act — sort by ModifiedDate (newest first)
        let state =
            AppState::new_with_settings(paths, None, SortMode::ModifiedDate, DEFAULT_CACHE_SIZE);

        // Assert — newest first: gamma, beta, alpha
        assert_eq!(state.image_paths, vec![gamma, beta, alpha]);
    }

    #[test]
    fn test_sort_modified_date_preserves_start_path() {
        use std::fs;
        use std::time::{Duration, SystemTime};

        // Arrange
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.txt");
        let b = dir.path().join("b.txt");
        let c = dir.path().join("c.txt");

        fs::write(&a, "a").unwrap();
        fs::write(&b, "b").unwrap();
        fs::write(&c, "c").unwrap();

        let now = SystemTime::now();
        filetime::set_file_mtime(
            &a,
            filetime::FileTime::from_system_time(now - Duration::from_secs(200)),
        )
        .unwrap();
        filetime::set_file_mtime(
            &b,
            filetime::FileTime::from_system_time(now - Duration::from_secs(100)),
        )
        .unwrap();
        filetime::set_file_mtime(&c, filetime::FileTime::from_system_time(now)).unwrap();

        let paths = vec![a.clone(), b.clone(), c.clone()];

        // Act — sort by ModifiedDate, start on b
        let state = AppState::new_with_settings(
            paths,
            Some(b.clone()),
            SortMode::ModifiedDate,
            DEFAULT_CACHE_SIZE,
        );

        // Assert — sorted newest first: c, b, a — and current_index points to b (index 1)
        assert_eq!(state.image_paths, vec![c, b, a]);
        assert_eq!(state.current_index, 1);
    }

    #[test]
    fn test_set_sort_mode_same_mode_no_resort() {
        // Arrange
        let paths = vec![PathBuf::from("zebra.png"), PathBuf::from("apple.jpg")];
        let mut state = AppState::new(paths.clone());

        // Act - set to same mode (Alphabetical is default)
        state.set_sort_mode(SortMode::Alphabetical);

        // Assert - order should be unchanged from initial (not sorted on new())
        assert_eq!(state.image_paths[0], paths[0]);
        assert_eq!(state.image_paths[1], paths[1]);
    }

    #[test]
    fn test_set_sort_mode_different_mode_triggers_sort() {
        // Arrange
        let paths = vec![PathBuf::from("zebra.png"), PathBuf::from("apple.jpg")];
        let mut state = AppState::new(paths);

        // Act - change to ModifiedDate, then back to Alphabetical
        state.set_sort_mode(SortMode::ModifiedDate);
        state.set_sort_mode(SortMode::Alphabetical);

        // Assert - should now be sorted alphabetically
        assert_eq!(
            state.image_paths[0].file_name().unwrap().to_string_lossy(),
            "apple.jpg"
        );
    }

    #[test]
    fn test_next_image_with_wrap_true() {
        // Arrange
        let paths = vec![PathBuf::from("a.png"), PathBuf::from("b.png")];
        let mut state = AppState::new(paths);
        state.current_index = 1; // Last image

        // Act
        state.next_image_with_wrap(true);

        // Assert - should wrap to first
        assert_eq!(state.current_index, 0);
    }

    #[test]
    fn test_next_image_with_wrap_false() {
        // Arrange
        let paths = vec![PathBuf::from("a.png"), PathBuf::from("b.png")];
        let mut state = AppState::new(paths);
        state.current_index = 1; // Last image

        // Act
        state.next_image_with_wrap(false);

        // Assert - should stay at last
        assert_eq!(state.current_index, 1);
    }

    #[test]
    fn test_previous_image_with_wrap_true() {
        // Arrange
        let paths = vec![PathBuf::from("a.png"), PathBuf::from("b.png")];
        let mut state = AppState::new(paths);
        // current_index is 0 (first image)

        // Act
        state.previous_image_with_wrap(true);

        // Assert - should wrap to last
        assert_eq!(state.current_index, 1);
    }

    #[test]
    fn test_previous_image_with_wrap_false() {
        // Arrange
        let paths = vec![PathBuf::from("a.png"), PathBuf::from("b.png")];
        let mut state = AppState::new(paths);
        // current_index is 0 (first image)

        // Act
        state.previous_image_with_wrap(false);

        // Assert - should stay at first
        assert_eq!(state.current_index, 0);
    }

    #[test]
    fn test_get_current_state_creates_new_with_defaults() {
        // Arrange
        let paths = vec![PathBuf::from("test.png")];
        let mut state = AppState::new(paths);
        let custom_filters = FilterSettings {
            brightness: 10.0,
            contrast: 20.0,
            gamma: 1.5,
        };

        // Act
        let image_state = state.get_current_state(custom_filters);

        // Assert - new state should use provided default filters
        assert_eq!(image_state.filters.brightness, 10.0);
        assert_eq!(image_state.filters.contrast, 20.0);
        assert_eq!(image_state.filters.gamma, 1.5);
    }

    #[test]
    fn test_get_current_state_returns_cached() {
        // Arrange
        let paths = vec![PathBuf::from("test.png")];
        let mut state = AppState::new(paths);

        // Save a custom state
        let mut custom_state = ImageState::new();
        custom_state.zoom = 2.5;
        state.save_current_state(custom_state);

        // Act - get state with different defaults (should return cached)
        let image_state = state.get_current_state(FilterSettings::default());

        // Assert - should return cached state, not new one
        assert_eq!(image_state.zoom, 2.5);
    }

    #[test]
    fn test_get_current_state_empty_list() {
        // Arrange
        let mut state = AppState::new(Vec::new());
        let custom_filters = FilterSettings {
            brightness: 5.0,
            contrast: 5.0,
            gamma: 1.2,
        };

        // Act
        let image_state = state.get_current_state(custom_filters);

        // Assert - should return default state with provided filters
        assert_eq!(image_state.filters.brightness, 5.0);
        assert_eq!(image_state.zoom, 1.0);
    }

    #[test]
    fn test_lru_eviction_preserves_recently_accessed() {
        // Arrange — cache size 2, insert states for "a" and "b"
        let paths = vec![
            PathBuf::from("a.png"),
            PathBuf::from("b.png"),
            PathBuf::from("c.png"),
        ];
        let mut state = AppState::new(paths);
        state.max_cache_size = 2;

        // Insert state for a.png
        state.current_index = 0;
        state.save_current_state(ImageState::new());

        // Insert state for b.png (cache now full)
        state.current_index = 1;
        state.save_current_state(ImageState::new());

        // Backdate both entries so the subsequent get_current_state refresh
        // produces a strictly newer Instant without needing thread::sleep
        let past = Instant::now() - std::time::Duration::from_secs(1);
        state
            .image_states
            .get_mut(&PathBuf::from("a.png"))
            .unwrap()
            .last_accessed = past;
        state
            .image_states
            .get_mut(&PathBuf::from("b.png"))
            .unwrap()
            .last_accessed = past;

        // Access a.png to refresh its last_accessed to now (strictly newer than `past`)
        state.current_index = 0;
        let _ = state.get_current_state(FilterSettings::default());

        // Insert state for c.png — should evict b.png (least recently accessed), not a.png
        state.current_index = 2;
        state.save_current_state(ImageState::new());

        // Assert — a.png was recently accessed so it survives; b.png is evicted
        assert!(state.image_states.contains_key(&PathBuf::from("a.png")));
        assert!(!state.image_states.contains_key(&PathBuf::from("b.png")));
        assert!(state.image_states.contains_key(&PathBuf::from("c.png")));
    }

    #[test]
    fn test_save_current_state_update_does_not_evict() {
        // Arrange — cache size 2, fill it
        let paths = vec![PathBuf::from("a.png"), PathBuf::from("b.png")];
        let mut state = AppState::new(paths);
        state.max_cache_size = 2;

        state.current_index = 0;
        state.save_current_state(ImageState::new());
        state.current_index = 1;
        state.save_current_state(ImageState::new());

        // Act — update a.png (already in cache, should NOT evict)
        state.current_index = 0;
        let mut updated = ImageState::new();
        updated.zoom = 3.0;
        state.save_current_state(updated);

        // Assert — both entries should still exist
        assert_eq!(state.image_states.len(), 2);
        assert_eq!(
            state
                .image_states
                .get(&PathBuf::from("a.png"))
                .unwrap()
                .zoom,
            3.0
        );
    }

    #[test]
    fn test_save_current_state_evicts_on_cache_full() {
        // Arrange
        let mut state = AppState::new(vec![PathBuf::from("current.png")]);
        state.max_cache_size = SMALL_CACHE_SIZE;

        // Fill the cache to capacity
        for i in 0..SMALL_CACHE_SIZE {
            let path = PathBuf::from(format!("image{}.png", i));
            let img_state = ImageState::new();
            state.image_states.insert(path, img_state);
        }

        // Act - save state for current image (should trigger eviction)
        let new_state = ImageState::new();
        state.save_current_state(new_state);

        // Assert - cache should not exceed max_cache_size
        assert!(state.image_states.len() <= state.max_cache_size);
    }

    #[test]
    fn test_save_current_state_empty_list_no_panic() {
        // Arrange
        let mut state = AppState::new(Vec::new());

        // Act - should not panic
        state.save_current_state(ImageState::new());

        // Assert - cache should be empty (no current image to save for)
        assert!(state.image_states.is_empty());
    }

    #[test]
    fn test_app_state_default_cache_size() {
        // Arrange & Act
        let state = AppState::default();

        // Assert
        assert_eq!(state.max_cache_size, DEFAULT_CACHE_SIZE);
    }

    #[test]
    fn test_remove_current_image_middle() {
        // Arrange
        let paths = vec![
            PathBuf::from("a.png"),
            PathBuf::from("b.png"),
            PathBuf::from("c.png"),
        ];
        let mut state = AppState::new(paths);
        state.current_index = 1; // "b.png"

        // Act
        let removed = state.remove_current_image();

        // Assert
        assert_eq!(removed, Some(PathBuf::from("b.png")));
        assert_eq!(state.image_paths.len(), 2);
        assert_eq!(state.current_index, 1); // now points to "c.png"
        assert_eq!(state.image_paths[1], PathBuf::from("c.png"));
    }

    #[test]
    fn test_remove_current_image_last() {
        // Arrange
        let paths = vec![PathBuf::from("a.png"), PathBuf::from("b.png")];
        let mut state = AppState::new(paths);
        state.current_index = 1; // last item

        // Act
        let removed = state.remove_current_image();

        // Assert
        assert_eq!(removed, Some(PathBuf::from("b.png")));
        assert_eq!(state.image_paths.len(), 1);
        assert_eq!(state.current_index, 0); // adjusted back
    }

    #[test]
    fn test_remove_current_image_first() {
        // Arrange
        let paths = vec![PathBuf::from("a.png"), PathBuf::from("b.png")];
        let mut state = AppState::new(paths);
        state.current_index = 0;

        // Act
        let removed = state.remove_current_image();

        // Assert
        assert_eq!(removed, Some(PathBuf::from("a.png")));
        assert_eq!(state.image_paths.len(), 1);
        assert_eq!(state.current_index, 0); // stays at 0
        assert_eq!(state.image_paths[0], PathBuf::from("b.png"));
    }

    #[test]
    fn test_remove_current_image_only_item() {
        // Arrange
        let paths = vec![PathBuf::from("a.png")];
        let mut state = AppState::new(paths);

        // Act
        let removed = state.remove_current_image();

        // Assert
        assert_eq!(removed, Some(PathBuf::from("a.png")));
        assert!(state.image_paths.is_empty());
        assert_eq!(state.current_index, 0);
    }

    #[test]
    fn test_remove_current_image_empty_list() {
        // Arrange
        let mut state = AppState::new(Vec::new());

        // Act
        let removed = state.remove_current_image();

        // Assert
        assert_eq!(removed, None);
    }

    #[test]
    fn test_remove_current_image_clears_cached_state() {
        // Arrange
        let paths = vec![PathBuf::from("a.png"), PathBuf::from("b.png")];
        let mut state = AppState::new(paths);
        state.current_index = 0;
        // Cache a state for a.png
        state
            .image_states
            .insert(PathBuf::from("a.png"), ImageState::new());

        // Act
        state.remove_current_image();

        // Assert - cached state for removed image should be gone
        assert!(!state.image_states.contains_key(&PathBuf::from("a.png")));
    }

    // -- SortMode label tests -------------------------------------------------

    #[test]
    fn test_short_label_all_variants() {
        assert_eq!(SortMode::Alphabetical.short_label(), "A");
        assert_eq!(SortMode::ModifiedDate.short_label(), "M");
        assert_eq!(SortMode::TypeAlpha.short_label(), "TA");
        assert_eq!(SortMode::TypeModified.short_label(), "TM");
    }

    #[test]
    fn test_long_label_all_variants() {
        assert_eq!(SortMode::Alphabetical.long_label(), "alphabetical");
        assert_eq!(SortMode::ModifiedDate.long_label(), "modified");
        assert_eq!(SortMode::TypeAlpha.long_label(), "type+alphabetical");
        assert_eq!(SortMode::TypeModified.long_label(), "type+modified");
    }

    // -- TypeModified sort mode -----------------------------------------------

    #[test]
    fn test_type_modified_sort_groups_by_type_then_mtime() {
        use std::fs;
        use std::time::{Duration, SystemTime};

        // Arrange — create real files with distinct types and modification times
        let dir = tempfile::tempdir().unwrap();

        let png_old = dir.path().join("old.png");
        let png_new = dir.path().join("new.png");
        let gif_file = dir.path().join("anim.gif");

        fs::write(&png_old, "a").unwrap();
        fs::write(&png_new, "b").unwrap();
        fs::write(&gif_file, "c").unwrap();

        let now = SystemTime::now();
        filetime::set_file_mtime(
            &png_old,
            filetime::FileTime::from_system_time(now - Duration::from_secs(200)),
        )
        .unwrap();
        filetime::set_file_mtime(&png_new, filetime::FileTime::from_system_time(now)).unwrap();
        filetime::set_file_mtime(
            &gif_file,
            filetime::FileTime::from_system_time(now - Duration::from_secs(100)),
        )
        .unwrap();

        let paths = vec![png_old.clone(), png_new.clone(), gif_file.clone()];

        // Act
        let state =
            AppState::new_with_settings(paths, None, SortMode::TypeModified, DEFAULT_CACHE_SIZE);

        // Assert — GIF group first (alphabetically before PNG), then PNG group.
        // Within each group, newest first.
        assert_eq!(state.image_paths[0], gif_file); // only GIF
        assert_eq!(state.image_paths[1], png_new); // newest PNG
        assert_eq!(state.image_paths[2], png_old); // oldest PNG
    }

    // -- Type filter --------------------------------------------------------

    fn names(paths: &[PathBuf]) -> Vec<String> {
        paths
            .iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect()
    }

    fn mixed_set() -> Vec<PathBuf> {
        ["a.png", "b.jpg", "c.png", "d.JPEG", "e.gif"]
            .iter()
            .map(PathBuf::from)
            .collect()
    }

    #[test]
    fn test_type_filter_on_limits_to_current_type_and_keeps_current() {
        let mut state = AppState::new(mixed_set());
        state.current_index = 2; // c.png

        state.toggle_type_filter();

        assert_eq!(state.type_filter, Some(ImageTypeGroup::Png));
        assert_eq!(names(&state.image_paths), ["a.png", "c.png"]);
        assert_eq!(state.current_image(), Some(&PathBuf::from("c.png")));
        assert_eq!(state.all_image_paths.len(), 5);
    }

    #[test]
    fn test_type_filter_merges_jpg_and_jpeg() {
        let mut state = AppState::new(mixed_set());
        state.current_index = 1; // b.jpg

        state.toggle_type_filter();

        assert_eq!(names(&state.image_paths), ["b.jpg", "d.JPEG"]);
    }

    #[test]
    fn test_type_filter_off_restores_all_and_keeps_current() {
        let mut state = AppState::new(mixed_set());
        state.current_index = 2; // c.png
        state.toggle_type_filter();
        state.next_image_with_wrap(true); // wraps to a.png within PNGs

        state.toggle_type_filter();

        assert_eq!(state.type_filter, None);
        assert_eq!(state.image_paths.len(), 5);
        assert_eq!(state.current_image(), Some(&PathBuf::from("a.png")));
    }

    #[test]
    fn test_type_filter_navigation_skips_other_types() {
        let mut state = AppState::new(mixed_set());
        state.toggle_type_filter(); // a.png → PNG only

        state.next_image_with_wrap(true);

        assert_eq!(state.current_image(), Some(&PathBuf::from("c.png")));
    }

    #[test]
    fn test_type_filter_with_no_image_stays_off() {
        let mut state = AppState::new(Vec::new());

        state.toggle_type_filter();

        assert_eq!(state.type_filter, None);
    }

    #[test]
    fn test_type_filter_survives_resort() {
        let mut state = AppState::new(mixed_set());
        state.current_index = 2; // c.png
        state.toggle_type_filter();

        state.set_sort_mode(SortMode::TypeAlpha);

        assert_eq!(names(&state.image_paths), ["a.png", "c.png"]);
        assert_eq!(state.current_image(), Some(&PathBuf::from("c.png")));
        assert_eq!(state.all_image_paths.len(), 5);
    }

    #[test]
    fn test_set_image_paths_reanchors_active_filter_to_new_image() {
        let mut state = AppState::new(mixed_set());
        state.toggle_type_filter(); // PNG

        state.set_image_paths(
            vec![
                PathBuf::from("x.gif"),
                PathBuf::from("y.png"),
                PathBuf::from("z.gif"),
            ],
            2,
        );

        assert_eq!(state.type_filter, Some(ImageTypeGroup::Gif));
        assert_eq!(names(&state.image_paths), ["x.gif", "z.gif"]);
        assert_eq!(state.current_image(), Some(&PathBuf::from("z.gif")));
    }

    #[test]
    fn test_set_image_paths_sorts_and_shows_start() {
        let mut state = AppState::new(Vec::new());

        state.set_image_paths(vec![PathBuf::from("b.png"), PathBuf::from("a.png")], 0);

        assert_eq!(names(&state.image_paths), ["a.png", "b.png"]);
        assert_eq!(state.current_image(), Some(&PathBuf::from("b.png")));
    }

    #[test]
    fn test_remove_under_type_filter_removes_from_full_set() {
        let mut state = AppState::new(mixed_set());
        state.toggle_type_filter(); // a.png → PNG only

        state.remove_current_image();

        assert_eq!(names(&state.image_paths), ["c.png"]);
        assert!(!state.all_image_paths.contains(&PathBuf::from("a.png")));
        state.toggle_type_filter();
        assert_eq!(state.image_paths.len(), 4);
    }

    #[test]
    fn test_remove_last_of_filtered_type_drops_filter() {
        let mut state = AppState::new(mixed_set());
        state.current_index = 4; // e.gif, the only GIF
        state.toggle_type_filter();

        state.remove_current_image();

        assert_eq!(state.type_filter, None);
        assert_eq!(state.image_paths.len(), 4);
        assert!(state.current_image().is_some());
    }

    // -- new_with_settings: start_path not found ------------------------------

    #[test]
    fn test_new_with_settings_start_path_not_found_defaults_to_zero() {
        // Arrange
        let paths = vec![PathBuf::from("a.png"), PathBuf::from("b.png")];
        let missing = PathBuf::from("nonexistent.png");

        // Act
        let state = AppState::new_with_settings(
            paths,
            Some(missing),
            SortMode::Alphabetical,
            DEFAULT_CACHE_SIZE,
        );

        // Assert — should default to index 0
        assert_eq!(state.current_index, 0);
    }
}
