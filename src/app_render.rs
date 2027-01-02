use super::*;
use crate::utils::debug_eprintln;

impl Render for App {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Keep the GPU-pipeline controls' output size and button states
        // current even while the pipeline is switched off.
        self.push_gpu_pipeline_dimensions(cx);

        // Auto-dismiss toast after 2.5 seconds
        if let Some(ref toast) = self.toast {
            if toast.created_at.elapsed() >= Duration::from_millis(2500) {
                self.toast = None;
            } else {
                window.request_animation_frame();
            }
        }

        // Check if async image loading has completed
        if self.viewer.check_async_load() {
            // Image loaded successfully or failed - load state and setup animation
            if let Some(path) = self.app_state.current_image().cloned() {
                // Load cached state FIRST so the restored current_frame is
                // available before we cache it / before LC reapply uses it.
                if self.settings.viewer_behavior.remember_per_image_state
                    && self.app_state.image_states.contains_key(&path)
                {
                    self.load_current_image_state(cx);
                }

                // Cache the restored frame on disk if the loader hadn't
                // pre-cached it (loader only pre-caches frames 0..3, but the
                // user's restored current_frame may be elsewhere). Without
                // this, render falls back to "Failed to load image frame"
                // when the user returns to a frame >= 3.
                if let Some(idx) = self
                    .viewer
                    .image_state
                    .animation
                    .as_ref()
                    .map(|a| a.current_frame)
                {
                    self.viewer.cache_frame(idx);
                }

                // Re-apply the GPU pipeline if the user is on the "show
                // processed" side of the 1/2 toggle.  Skipped silently
                // when `gpu_pipeline_enabled` is false (they pressed `1`)
                // or every stage is identity with resize=1× (nothing to do).
                self.reapply_gpu_pipeline_if_active(cx);

                if !(self.settings.viewer_behavior.remember_per_image_state
                    && self.app_state.image_states.contains_key(&path))
                {
                    // Apply default zoom mode from settings for new images
                    use crate::state::settings::ZoomMode;
                    match self.settings.viewer_behavior.default_zoom_mode {
                        ZoomMode::FitToWindow => {
                            self.viewer.fit_to_window();
                        }
                        ZoomMode::OneHundredPercent => {
                            self.viewer.set_one_hundred_percent();
                        }
                    }

                    // Reset filter controls to default (no filters)
                    let default_filters = state::image_state::FilterSettings {
                        brightness: 0.0,
                        contrast: 0.0,
                        gamma: 1.0,
                    };
                    self.filter_controls.update(cx, |controls, cx| {
                        controls.update_from_filters(default_filters, cx);
                    });
                }

                // Apply animation auto-play setting
                if let Some(ref mut anim_state) = self.viewer.image_state.animation {
                    // Set is_playing based on settings (unless we loaded cached state)
                    if !self.settings.viewer_behavior.remember_per_image_state
                        || !self.app_state.image_states.contains_key(&path)
                    {
                        anim_state.is_playing = self.settings.viewer_behavior.animation_auto_play;
                    }

                    if anim_state.is_playing {
                        self.last_frame_update = Instant::now();
                    }
                }
            }

            // Request re-render to show the loaded image
            cx.notify();
        }

        // Check if filter processing has completed; install the in-memory result immediately.
        if self.viewer.check_filter_processing() {
            cx.notify();
        }

        // GPU pipeline worker: install the result on completion and keep the
        // render loop ticking while a worker is in flight, same pattern as LC.
        if self.viewer.check_gpu_processing() {
            cx.notify();
        }
        // Not while another toast is up: it may be confirming a deletion.
        if self.toast.is_none()
            && let Some(error) = self.viewer.gpu_error.take()
        {
            eprintln!("GPU processing failed: {error}");
            self.toast = Some(ToastState {
                message: "GPU processing failed".into(),
                detail: Some(error),
                is_error: true,
                created_at: Instant::now(),
            });
            // Starts the frames that dismiss it; `notify` does nothing here,
            // while the window is being drawn.
            window.request_animation_frame();
        }
        if self.viewer.is_processing_gpu() {
            window.request_animation_frame();
        }

        // --- SVG dynamic re-rasterization ---
        let svg_just_finished = self.viewer.check_svg_reraster_processing();
        if svg_just_finished {
            self.viewer.pending_svg_reraster_preload_frames = 0;
            window.request_animation_frame();
            cx.notify();
        }

        if self.viewer.pending_svg_reraster_path.is_some() {
            if !svg_just_finished {
                self.viewer.pending_svg_reraster_preload_frames += 1;
            }
            if self.viewer.pending_svg_reraster_preload_frames >= 3 {
                self.viewer.apply_pending_svg_reraster();
                cx.notify();
            } else {
                window.request_animation_frame();
            }
        }

        if self.viewer.last_zoom_pan_change.is_some() {
            if self.viewer.check_svg_reraster_needed() {
                window.request_animation_frame();
            } else {
                // Debounce timer hasn't elapsed yet, keep polling
                window.request_animation_frame();
            }
        }

        if self.viewer.is_svg_rerastering {
            window.request_animation_frame();
        }

        // If still loading or processing filters, request another render to check again
        if self.viewer.is_loading || self.viewer.is_processing_filters {
            window.request_animation_frame();
        }

        // Update viewer's viewport size from window's drawable content area
        let viewport_size = window.viewport_size();
        self.viewer.update_viewport_size(viewport_size);

        // Nearest-neighbor overlay: match it to the view drawn below.
        let nearest = self.settings.viewer_behavior.nearest_neighbor;
        self.viewer.update_nearest_overlay(nearest, window, cx);
        // GPUI redraws only the window that first asked for a file, and that may
        // be another one.
        if self.viewer.nearest_waiting {
            window.request_animation_frame();
        }

        // Set preload paths for next/previous images to prime GPU cache
        // This must happen in render() so images are preloaded BEFORE navigation occurs
        // This eliminates black flashing by ensuring textures are already in GPU memory
        self.viewer.preload_paths.clear();
        if let Some(next_path) = self.app_state.next_image_path() {
            self.viewer.preload_paths.push(next_path.clone());
        }
        if let Some(prev_path) = self.app_state.previous_image_path() {
            self.viewer.preload_paths.push(prev_path.clone());
        }

        // Update animation frame if playing (GPUI's suggested pattern).
        // Playback runs even when LC is mid-batch; unfilled frames fall back
        // to the unprocessed source so the user sees motion immediately.
        let should_update_animation = self
            .viewer
            .image_state
            .animation
            .as_ref()
            .map(|a| a.is_playing && a.frame_count > 0)
            .unwrap_or(false);

        if should_update_animation {
            // Progressive frame caching: cache next 3 frames ahead of playback
            if let Some(ref anim_state) = self.viewer.image_state.animation {
                let current = anim_state.current_frame;
                let total = anim_state.frame_count;

                // Cache next 3 frames ahead (look-ahead caching)
                for offset in 1..=3 {
                    let frame_to_cache = (current + offset) % total;
                    self.viewer.cache_frame(frame_to_cache);
                }
            }

            // Compute frame advancement under a short-lived borrow, then
            // apply it via `set_current_frame` so the size-aware rescale
            // fires when frame dimensions differ.
            let advance: Option<usize> = {
                if let Some(ref anim_state) = self.viewer.image_state.animation {
                    let now = Instant::now();
                    let elapsed = now.duration_since(self.last_frame_update).as_millis() as u32;
                    let frame_duration = anim_state
                        .frame_durations
                        .get(anim_state.current_frame)
                        .copied()
                        .unwrap_or(100);
                    if elapsed >= frame_duration {
                        let next = (anim_state.current_frame + 1) % anim_state.frame_count;
                        debug_eprintln!(
                            "[ANIMATION] Advancing from frame {} to frame {}",
                            anim_state.current_frame,
                            next
                        );
                        Some(next)
                    } else {
                        None
                    }
                } else {
                    None
                }
            };
            if let Some(next) = advance {
                self.last_frame_update = Instant::now();
                let frame_changed = self.viewer.set_current_frame(next);
                // Re-run the GPU pipeline on the freshly displayed frame so
                // playback shows processed frames (the cached render is keyed
                // on frame index, so unchanged params still re-process).
                if frame_changed {
                    self.reapply_gpu_pipeline_if_active(cx);
                }
            }

            // Request next animation frame (GPUI's pattern for continuous animation)
            window.request_animation_frame();
        }

        // Update Z-drag state based on z_key_held
        if self.z_key_held && self.viewer.z_drag_state.is_none() {
            self.viewer.z_drag_state = Some(None);
        } else if !self.z_key_held && self.viewer.z_drag_state.is_some() {
            self.viewer.z_drag_state = None;
        }

        // (Spacebar-drag removed: click-and-drag pans directly now.)

        // Calculate background color once
        let active_bg = self.settings.appearance.active_background_color();
        let bg_color = rgb(((active_bg[0] as u32) << 16)
            | ((active_bg[1] as u32) << 8)
            | (active_bg[2] as u32));

        // Main content area (takes remaining space after menu bar)
        let content = div()
            .flex_1()
            .min_h_0() // Allow shrinking below content size
            .bg(bg_color)
            .when(self.drag_over, |div| {
                // Show highlighted border when dragging files over the window
                div.border_4().border_color(gpui::rgb(0x50fa7b)) // Green highlight
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _window, cx| {
                    this.mouse_button_down = true;

                    // Close menu bar when clicking on main content (Windows/Linux)
                    #[cfg(not(target_os = "macos"))]
                    this.menu_bar.update(cx, |mb, cx| mb.close_menu(cx));

                    // Start Z-drag zoom if Z key is being held
                    if this.viewer.z_drag_state.is_some() {
                        let y: f32 = event.position.y.into();
                        let x: f32 = event.position.x.into();
                        // Store: (last_x, last_y, center_x, center_y) for zoom centering
                        this.viewer.z_drag_state = Some(Some((x, y, x, y)));
                        cx.notify();
                    } else {
                        // Start drag-to-pan (no modifier key needed)
                        let x: f32 = event.position.x.into();
                        let y: f32 = event.position.y.into();
                        this.viewer.drag_pan_state = Some((x, y));
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _event: &MouseUpEvent, _window, cx| {
                    this.mouse_button_down = false;

                    // End drag-to-pan (only save state if drag actually moved)
                    if this.viewer.drag_pan_state.take().is_some() {
                        if this.viewer.drag_pan_moved {
                            this.save_current_image_state();
                            this.viewer.drag_pan_moved = false;
                            cx.notify();
                        }
                    }
                    // End Z-drag zoom (but keep Z key state active if still held)
                    else if this.viewer.z_drag_state.is_some() {
                        // Reset to held-but-not-dragging
                        this.viewer.z_drag_state = Some(None);
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _window, cx| {
                // Check if mouse button is actually pressed (safety check for button released outside window)
                let button_actually_pressed = event.pressed_button.is_some();

                // If we think the button is down but the event says it's not, correct our state
                if this.mouse_button_down && !button_actually_pressed {
                    this.mouse_button_down = false;
                    // End drag-to-pan if active
                    if this.viewer.drag_pan_state.is_some() {
                        this.viewer.drag_pan_state = None;
                        this.viewer.drag_pan_moved = false;
                    }
                    // End Z-drag zoom if active
                    if this.viewer.z_drag_state.is_some() {
                        this.viewer.z_drag_state = Some(None);
                    }
                }

                // Handle drag-to-pan (only if mouse button is down and we have valid drag data)
                if this.mouse_button_down && button_actually_pressed {
                    if let Some((last_x, last_y)) = this.viewer.drag_pan_state {
                        let current_x: f32 = event.position.x.into();
                        let current_y: f32 = event.position.y.into();

                        // Calculate 1:1 pixel movement delta
                        let delta_x = current_x - last_x;
                        let delta_y = current_y - last_y;

                        // Apply pan directly (1:1 pixel movement)
                        this.viewer.pan(delta_x, delta_y);
                        this.viewer.drag_pan_moved = true;

                        // Update last position for next delta calculation
                        this.viewer.drag_pan_state = Some((current_x, current_y));

                        this.viewer.notify_svg_zoom_pan_changed();
                        cx.notify();
                        return; // Don't process Z-drag if we're panning
                    }
                }

                // Handle Z-drag zoom (only if mouse button is down and we have valid drag data)
                if this.mouse_button_down && button_actually_pressed {
                    if let Some(Some((last_x, last_y, center_x, center_y))) =
                        this.viewer.z_drag_state
                    {
                        let current_y: f32 = event.position.y.into();
                        let current_x: f32 = event.position.x.into();

                        // Calculate INCREMENTAL delta from LAST position (not initial)
                        let delta_y = last_y - current_y; // Up is positive (zoom in)
                        let delta_x = current_x - last_x; // Right is positive (zoom in)
                        let combined_delta = delta_y + delta_x;

                        // Get the current zoom level (which changes during drag)
                        let current_zoom = this.viewer.image_state.zoom;

                        // Scale zoom change proportionally to CURRENT zoom level
                        let sensitivity = this.settings.keyboard_mouse.z_drag_sensitivity;
                        let zoom_change = combined_delta * sensitivity * current_zoom;
                        let new_zoom = utils::zoom::clamp_zoom(current_zoom + zoom_change);

                        // Apply zoom centered on initial click position
                        let old_zoom = this.viewer.image_state.zoom;
                        this.viewer.image_state.zoom = new_zoom;

                        // Adjust pan to keep the click position at the same location
                        let (pan_x, pan_y) = this.viewer.image_state.pan;
                        let cursor_in_image_x = (center_x - pan_x) / old_zoom;
                        let cursor_in_image_y = (center_y - pan_y) / old_zoom;
                        let new_pan_x = center_x - cursor_in_image_x * new_zoom;
                        let new_pan_y = center_y - cursor_in_image_y * new_zoom;

                        this.viewer.image_state.pan = (new_pan_x, new_pan_y);
                        this.viewer.image_state.is_fit_to_window = false;

                        // Update last position for next delta calculation
                        this.viewer.z_drag_state =
                            Some(Some((current_x, current_y, center_x, center_y)));

                        this.viewer.notify_svg_zoom_pan_changed();
                        cx.notify();
                    }
                }
            }))
            .on_scroll_wheel(cx.listener(|this, event: &ScrollWheelEvent, _window, cx| {
                // Only handle scroll if Ctrl/Cmd is held
                // Use 'platform' field which is Cmd on macOS, Ctrl on other platforms
                if event.modifiers.platform {
                    // Get scroll delta in pixels (use window line height for conversion if needed)
                    let line_height = px(16.0); // Standard line height
                    let delta_y: f32 = event.delta.pixel_delta(line_height).y.into();

                    // Positive delta_y means scrolling down (zoom out)
                    // Negative delta_y means scrolling up (zoom in)
                    let zoom_in = delta_y < 0.0;

                    // Get cursor position relative to the viewport
                    let cursor_x: f32 = event.position.x.into();
                    let cursor_y: f32 = event.position.y.into();

                    // Use scroll wheel sensitivity from settings
                    let zoom_step = this.settings.keyboard_mouse.scroll_wheel_sensitivity;
                    this.viewer
                        .zoom_toward_point(cursor_x, cursor_y, zoom_in, zoom_step);
                    this.save_current_image_state();
                    cx.notify();
                }
            }))
            .on_drag_move(cx.listener(
                |this, _event: &DragMoveEvent<ExternalPaths>, _window, cx| {
                    // Set drag-over state to show visual feedback
                    if !this.drag_over {
                        this.drag_over = true;
                        cx.notify();
                    }
                },
            ))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                // Clear drag-over state
                this.drag_over = false;
                this.handle_dropped_files(paths, window, cx);
            }))
            .child(self.viewer.render_view(
                active_bg,
                self.settings.appearance.overlay_transparency,
                self.settings.appearance.font_size_scale,
                self.show_zoom_indicator,
                window,
                cx,
            ))
            // Render overlays on top with proper z-order
            .when(self.show_help, |el| el.child(self.help_overlay.clone()))
            .when(self.show_debug, |el| {
                let image_dimensions = self
                    .viewer
                    .current_image
                    .as_ref()
                    .map(|img| (img.width, img.height));
                self.debug_overlay.update(cx, |overlay, _cx| {
                    overlay.update_config(DebugOverlayConfig {
                        current_path: self.app_state.current_image().cloned(),
                        current_index: self.app_state.current_index,
                        total_images: self.app_state.image_paths.len(),
                        zoom: self.viewer.image_state.zoom,
                        pan: self.viewer.image_state.pan,
                        is_fit_to_window: self.viewer.image_state.is_fit_to_window,
                        image_dimensions,
                        viewport_size: self.viewer.viewport_size,
                        sort_mode: self.app_state.sort_mode,
                        type_filter: self.app_state.type_filter,
                        overlay_transparency: self.settings.appearance.overlay_transparency,
                        font_size_scale: self.settings.appearance.font_size_scale,
                    });
                });
                el.child(self.debug_overlay.clone())
            })
            .when(self.show_settings, |el| {
                el.child(self.settings_window.clone())
            })
            // Delete confirmation card at bottom-center
            .when_some(self.pending_delete, |el, mode| {
                let current_path = self.app_state.current_image().cloned();
                let filename = current_path
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .and_then(|n| n.to_str())
                    .unwrap_or("file")
                    .to_string();
                let full_path = current_path
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
                let button_label = match mode {
                    DeleteMode::Trash => "Delete",
                    DeleteMode::Permanent => "Permanently Delete",
                };
                el.child(
                    div()
                        .absolute()
                        .bottom(px(48.0))
                        .w_full()
                        .flex()
                        .justify_center()
                        .child(
                            // Card background
                            div()
                                .bg(rgba(0x1e1e1eee))
                                .border_1()
                                .border_color(rgba(0xff555599))
                                .rounded(px(10.0))
                                .px(px(20.0))
                                .py(px(16.0))
                                .shadow_lg()
                                .max_w(px(500.0))
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(px(10.0))
                                // Filename
                                .child(
                                    div()
                                        .text_color(rgb(0xffffff))
                                        .text_size(px(14.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_align(TextAlign::Center)
                                        .child(filename),
                                )
                                // Full path
                                .child(
                                    div()
                                        .text_color(rgb(0x888888))
                                        .text_size(px(11.0))
                                        .text_align(TextAlign::Center)
                                        .max_w(px(460.0))
                                        .overflow_x_hidden()
                                        .text_ellipsis()
                                        .child(full_path),
                                )
                                // Delete button
                                .child(
                                    div()
                                        .id("delete-confirm-btn")
                                        .cursor_pointer()
                                        .bg(rgba(0xff5555ff))
                                        .hover(|s| s.bg(rgba(0xff3333ff)))
                                        .rounded(px(6.0))
                                        .px(px(24.0))
                                        .py(px(8.0))
                                        .text_color(rgb(0xffffff))
                                        .font_weight(FontWeight::BOLD)
                                        .text_size(px(13.0))
                                        .child(button_label)
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(
                                                |this, _event: &MouseDownEvent, window, cx| {
                                                    this.handle_confirm_delete(window, cx);
                                                },
                                            ),
                                        ),
                                )
                                // Esc hint
                                .child(
                                    div()
                                        .text_color(rgb(0x666666))
                                        .text_size(px(11.0))
                                        .child("Press Esc to cancel"),
                                ),
                        ),
                )
            })
            // Toast notification at bottom-center (near delete card position)
            .when_some(self.toast.clone(), |el, toast| {
                let border_color = if toast.is_error {
                    rgba(0xff5555ff)
                } else {
                    rgba(0x50fa7bff)
                };
                let mut toast_el = div()
                    .bg(rgba(0x1e1e1eee))
                    .border_1()
                    .border_color(border_color)
                    .rounded(px(8.0))
                    .px(px(16.0))
                    .py(px(10.0))
                    .shadow_lg()
                    .max_w(px(500.0))
                    .child(
                        div()
                            .text_color(rgb(0xffffff))
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(toast.message),
                    );
                if let Some(detail) = toast.detail {
                    toast_el = toast_el.child(
                        div()
                            .text_color(rgb(0xaaaaaa))
                            .text_size(px(11.0))
                            .mt(px(2.0))
                            .overflow_x_hidden()
                            .text_ellipsis()
                            .child(detail),
                    );
                }
                el.child(
                    div()
                        .absolute()
                        .bottom(px(48.0))
                        .w_full()
                        .flex()
                        .justify_center()
                        .child(toast_el),
                )
            });

        // Outer container with menu bar (Windows/Linux) and content
        // Action handlers are registered here so they're available for menu items
        div()
            .track_focus(&self.focus_handle)
            .focus(|s| s)
            // Enable ImageViewer key context (for arrow key navigation) only when no modal is open
            .when(!self.show_settings, |div| div.key_context("ImageViewer"))
            .size_full()
            .flex()
            .flex_col()
            .bg(bg_color)
            // Add menu bar for Windows/Linux
            .when(cfg!(not(target_os = "macos")), |el| {
                #[cfg(not(target_os = "macos"))]
                {
                    el.child(self.menu_bar.clone())
                }
                #[cfg(target_os = "macos")]
                {
                    el
                }
            })
            .child(content)
            // Key handler for Z-drag zoom mode - must be on focused element
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                // Don't process keyboard events if modal overlays are open
                if this.is_modal_open() {
                    return;
                }

                // Check for Z key press (without modifiers)
                if event.keystroke.key.as_str() == "z"
                    && !event.keystroke.modifiers.shift
                    && !event.keystroke.modifiers.control
                    && !event.keystroke.modifiers.platform
                    && !event.keystroke.modifiers.alt
                {
                    // Enable Z-drag zoom mode
                    this.z_key_held = true;
                    cx.notify();
                }
            }))
            .on_key_up(cx.listener(|this, event: &KeyUpEvent, _window, cx| {
                // Check for Z key release
                if event.keystroke.key.as_str() == "z" {
                    // Disable Z-drag zoom mode and save state
                    if this.z_key_held {
                        this.z_key_held = false;
                        this.save_current_image_state();
                        cx.notify();
                    }
                }
            }))
            // Action handlers - registered on focused element so menu items work
            // Cmd+W closes just this image window; the app quits once the last
            // one is gone (see `on_window_closed` in `main.rs`).  Cmd+Q is the
            // gesture that quits outright.
            .on_action(|_: &CloseWindow, window, _cx| {
                window.remove_window();
            })
            .on_action(cx.listener(|this, _: &EscapePressed, window, cx| {
                this.handle_escape(window, cx);
            }))
            .on_action(cx.listener(|this, _: &NextImage, window, cx| {
                this.handle_next_image(window, cx);
            }))
            .on_action(cx.listener(|this, _: &PreviousImage, window, cx| {
                this.handle_previous_image(window, cx);
            }))
            .on_action(
                cx.listener(|this, _: &ToggleAnimationPlayPause, window, cx| {
                    this.handle_toggle_animation(window, cx);
                }),
            )
            .on_action(cx.listener(|this, _: &NextFrame, window, cx| {
                this.handle_next_frame(window, cx);
            }))
            .on_action(cx.listener(|this, _: &PreviousFrame, window, cx| {
                this.handle_previous_frame(window, cx);
            }))
            .on_action(cx.listener(|this, _: &SortAlphabetical, window, cx| {
                this.handle_sort_alphabetical(window, cx);
            }))
            .on_action(cx.listener(|this, _: &SortByModified, window, cx| {
                this.handle_sort_by_modified(window, cx);
            }))
            .on_action(cx.listener(|this, _: &SortByTypeToggle, window, cx| {
                this.handle_sort_by_type_toggle(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleTypeFilter, window, cx| {
                this.handle_toggle_type_filter(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleGpuPipeline, window, cx| {
                this.handle_toggle_gpu_pipeline(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ResetGpuPipeline, window, cx| {
                this.handle_reset_gpu_pipeline(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ZoomIn, window, cx| {
                this.handle_zoom_in(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ZoomOut, window, cx| {
                this.handle_zoom_out(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ZoomReset, window, cx| {
                this.handle_zoom_reset(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ZoomResetAndCenter, window, cx| {
                this.handle_zoom_reset_and_center(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ZoomInFast, window, cx| {
                this.handle_zoom_in_fast(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ZoomOutFast, window, cx| {
                this.handle_zoom_out_fast(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ZoomInSlow, window, cx| {
                this.handle_zoom_in_slow(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ZoomOutSlow, window, cx| {
                this.handle_zoom_out_slow(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ZoomInIncremental, window, cx| {
                this.handle_zoom_in_incremental(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ZoomOutIncremental, window, cx| {
                this.handle_zoom_out_incremental(window, cx);
            }))
            .on_action(cx.listener(|this, _: &PanUp, window, cx| {
                this.handle_pan_up(window, cx);
            }))
            .on_action(cx.listener(|this, _: &PanDown, window, cx| {
                this.handle_pan_down(window, cx);
            }))
            .on_action(cx.listener(|this, _: &PanLeft, window, cx| {
                this.handle_pan_left(window, cx);
            }))
            .on_action(cx.listener(|this, _: &PanRight, window, cx| {
                this.handle_pan_right(window, cx);
            }))
            .on_action(cx.listener(|this, _: &PanUpFast, window, cx| {
                this.handle_pan_up_fast(window, cx);
            }))
            .on_action(cx.listener(|this, _: &PanDownFast, window, cx| {
                this.handle_pan_down_fast(window, cx);
            }))
            .on_action(cx.listener(|this, _: &PanLeftFast, window, cx| {
                this.handle_pan_left_fast(window, cx);
            }))
            .on_action(cx.listener(|this, _: &PanRightFast, window, cx| {
                this.handle_pan_right_fast(window, cx);
            }))
            .on_action(cx.listener(|this, _: &PanUpSlow, window, cx| {
                this.handle_pan_up_slow(window, cx);
            }))
            .on_action(cx.listener(|this, _: &PanDownSlow, window, cx| {
                this.handle_pan_down_slow(window, cx);
            }))
            .on_action(cx.listener(|this, _: &PanLeftSlow, window, cx| {
                this.handle_pan_left_slow(window, cx);
            }))
            .on_action(cx.listener(|this, _: &PanRightSlow, window, cx| {
                this.handle_pan_right_slow(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleHelp, window, cx| {
                this.handle_toggle_help(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleDebug, window, cx| {
                this.handle_toggle_debug(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleZoomIndicator, window, cx| {
                this.handle_toggle_zoom_indicator(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleBackground, window, cx| {
                this.handle_toggle_background(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleNearestNeighbor, window, cx| {
                this.handle_toggle_nearest_neighbor(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleSettings, window, cx| {
                this.handle_toggle_settings(window, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseSettings, window, cx| {
                this.handle_close_settings(window, cx);
            }))
            .on_action(
                cx.listener(|this, _: &ResetSettingsToDefaults, window, cx| {
                    this.handle_reset_settings_to_defaults(window, cx);
                }),
            )
            .on_action(
                cx.listener(|this, _: &rpview::LoadOversizedImageAnyway, window, cx| {
                    this.handle_load_oversized_image_anyway(window, cx);
                }),
            )
            .on_action(cx.listener(|this, _: &ToggleFilters, window, cx| {
                this.handle_toggle_filters(window, cx);
            }))
            .on_action(cx.listener(|this, _: &DisableFilters, window, cx| {
                this.handle_disable_filters(window, cx);
            }))
            .on_action(cx.listener(|this, _: &EnableFilters, window, cx| {
                this.handle_enable_filters(window, cx);
            }))
            .on_action(cx.listener(|this, _: &RecallSlot3, window, cx| {
                this.handle_recall_slot(3, window, cx);
            }))
            .on_action(cx.listener(|this, _: &RecallSlot4, window, cx| {
                this.handle_recall_slot(4, window, cx);
            }))
            .on_action(cx.listener(|this, _: &RecallSlot5, window, cx| {
                this.handle_recall_slot(5, window, cx);
            }))
            .on_action(cx.listener(|this, _: &RecallSlot6, window, cx| {
                this.handle_recall_slot(6, window, cx);
            }))
            .on_action(cx.listener(|this, _: &RecallSlot7, window, cx| {
                this.handle_recall_slot(7, window, cx);
            }))
            .on_action(cx.listener(|this, _: &RecallSlot8, window, cx| {
                this.handle_recall_slot(8, window, cx);
            }))
            .on_action(cx.listener(|this, _: &RecallSlot9, window, cx| {
                this.handle_recall_slot(9, window, cx);
            }))
            .on_action(cx.listener(|this, _: &StoreSlot3, window, cx| {
                this.handle_store_slot(3, window, cx);
            }))
            .on_action(cx.listener(|this, _: &StoreSlot4, window, cx| {
                this.handle_store_slot(4, window, cx);
            }))
            .on_action(cx.listener(|this, _: &StoreSlot5, window, cx| {
                this.handle_store_slot(5, window, cx);
            }))
            .on_action(cx.listener(|this, _: &StoreSlot6, window, cx| {
                this.handle_store_slot(6, window, cx);
            }))
            .on_action(cx.listener(|this, _: &StoreSlot7, window, cx| {
                this.handle_store_slot(7, window, cx);
            }))
            .on_action(cx.listener(|this, _: &StoreSlot8, window, cx| {
                this.handle_store_slot(8, window, cx);
            }))
            .on_action(cx.listener(|this, _: &StoreSlot9, window, cx| {
                this.handle_store_slot(9, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ResetFilters, window, cx| {
                this.handle_reset_filters(window, cx);
            }))
            .on_action(cx.listener(|this, _: &BrightnessUp, window, cx| {
                this.handle_brightness_up(window, cx);
            }))
            .on_action(cx.listener(|this, _: &BrightnessDown, window, cx| {
                this.handle_brightness_down(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ContrastUp, window, cx| {
                this.handle_contrast_up(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ContrastDown, window, cx| {
                this.handle_contrast_down(window, cx);
            }))
            .on_action(cx.listener(|this, _: &GammaUp, window, cx| {
                this.handle_gamma_up(window, cx);
            }))
            .on_action(cx.listener(|this, _: &GammaDown, window, cx| {
                this.handle_gamma_down(window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenFile, window, cx| {
                this.handle_open_file(window, cx);
            }))
            .on_action(cx.listener(|this, _: &SaveFile, window, cx| {
                this.handle_save_file(window, cx);
            }))
            .on_action(cx.listener(|this, _: &SaveFileToDownloads, window, cx| {
                this.handle_save_file_to_downloads(window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenInExternalViewer, window, cx| {
                this.handle_open_in_external_viewer(window, cx);
            }))
            .on_action(
                cx.listener(|this, _: &OpenInExternalViewerAndQuit, window, cx| {
                    this.handle_open_in_external_viewer_and_quit(window, cx);
                }),
            )
            .on_action(cx.listener(|this, _: &OpenInExternalEditor, window, cx| {
                this.handle_open_in_external_editor(window, cx);
            }))
            .on_action(cx.listener(|this, _: &RevealInFinder, window, cx| {
                this.handle_reveal_in_finder(window, cx);
            }))
            .on_action(cx.listener(|this, _: &RequestDelete, window, cx| {
                this.handle_request_delete(window, cx);
            }))
            .on_action(cx.listener(|this, _: &RequestPermanentDelete, window, cx| {
                this.handle_request_permanent_delete(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ConfirmDelete, window, cx| {
                this.handle_confirm_delete(window, cx);
            }))
    }
}

#[cfg(test)]
mod tests {
    // Not a glob, which would replace `test` with the attribute from GPUI.
    use crate::components::ImageViewer;
    use crate::state::{AppSettings, AppState};
    use crate::{App, ToastState, build_app};
    use gpui::{TestAppContext, VisualTestContext, WindowHandle, px, size};
    use std::path::Path;
    use std::time::{Duration, Instant};

    fn open_window(cx: &mut TestAppContext) -> WindowHandle<App> {
        cx.add_window(|window, cx| {
            let focus_handle = cx.focus_handle();
            build_app(
                AppState::new(Vec::new()),
                ImageViewer::new(focus_handle.clone()),
                focus_handle,
                AppSettings::default(),
                window,
                cx,
            )
        })
    }

    /// Draws the window after `change`, then gives the toast it shows.
    fn toast_after(
        window: WindowHandle<App>,
        cx: &mut TestAppContext,
        change: impl FnOnce(&mut App),
    ) -> Option<ToastState> {
        window
            .update(cx, |app, _window, cx| {
                change(app);
                cx.notify();
            })
            .unwrap();
        cx.run_until_parked();
        window.read_with(cx, |app, _| app.toast.clone()).unwrap()
    }

    /// Navigates to the file at `path`, and returns once it is on screen.
    fn show_file(path: &Path, window: WindowHandle<App>, cx: &mut TestAppContext) {
        window
            .update(cx, |app, window, cx| {
                app.app_state = AppState::new(vec![path.to_path_buf()]);
                app.update_viewer(window, cx);
            })
            .unwrap();
        // The header is read on a thread of its own.
        let deadline = Instant::now() + Duration::from_secs(10);
        while window
            .read_with(cx, |app, _| app.viewer.is_loading)
            .unwrap()
        {
            assert!(Instant::now() < deadline, "the load never ended");
            std::thread::sleep(Duration::from_millis(5));
            window.update(cx, |_, _, cx| cx.notify()).unwrap();
        }
        // A test window has no frames, so it is not redrawn after a decode.
        cx.run_until_parked();
        window.update(cx, |_, _, cx| cx.notify()).unwrap();
        cx.run_until_parked();
    }

    /// Whether a window shows an error after navigating to the file at `path`.
    /// The window is a new one each time: GPUI never clears `debug_bounds`.
    fn shows_an_error(path: &Path, cx: &mut TestAppContext) -> bool {
        let window = open_window(cx);
        show_file(path, window, cx);
        VisualTestContext::from_window(window.into(), cx)
            .debug_bounds("error-display")
            .is_some()
    }

    #[gpui::test]
    fn nearest_zoom_never_draws_the_smoothed_image(cx: &mut TestAppContext) {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("a.png");
        // Large enough that the resize below changes the fit-to-window zoom.
        image::RgbaImage::new(600, 600).save(&path).unwrap();
        let window = open_window(cx);
        window
            .update(cx, |app, _, _| {
                app.settings.viewer_behavior.nearest_neighbor = true;
            })
            .unwrap();
        show_file(&path, window, cx);

        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.simulate_resize(size(px(500.0), px(400.0)));
        cx.run_until_parked();

        let sharp = window.read_with(&cx, |app, _| app.viewer.nearest_overlay_to_draw().is_some());
        assert!(sharp.unwrap());
        assert!(cx.debug_bounds("image").is_none());
    }

    #[gpui::test]
    fn navigating_to_a_file_decodes_it_again_after_a_failure(cx: &mut TestAppContext) {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("a.tga");
        image::RgbImage::new(4, 4).save(&path).unwrap();
        let whole = std::fs::read(&path).unwrap();
        std::fs::write(&path, &whole[..20]).unwrap();
        assert!(shows_an_error(&path, cx));

        std::fs::write(&path, whole).unwrap();
        assert!(!shows_an_error(&path, cx));
    }

    #[gpui::test]
    fn a_gpu_error_is_shown_once_no_other_toast_is(cx: &mut TestAppContext) {
        let window = open_window(cx);
        let deleted = |created_at| ToastState {
            message: "Moved to Trash: a.png".into(),
            detail: None,
            is_error: false,
            created_at,
        };

        let toast = toast_after(window, cx, |app| {
            app.toast = Some(deleted(Instant::now()));
            app.viewer.gpu_error = Some("no luck".into());
        });
        assert_eq!(toast.unwrap().message, "Moved to Trash: a.png");

        let toast = toast_after(window, cx, |app| {
            app.toast = Some(deleted(Instant::now() - Duration::from_secs(3)));
        })
        .unwrap();
        assert_eq!(toast.message, "GPU processing failed");
        assert_eq!(toast.detail.as_deref(), Some("no luck"));
        assert!(toast.is_error);
    }
}
