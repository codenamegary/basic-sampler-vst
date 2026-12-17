use super::*;

#[test]
fn slint_surface_renders_resizes_and_handles_file_loads() {
    let bridge = Arc::new(SharedAudioBridge::new());
    let mut surface =
        ViewSurface::new(VIEW_WIDTH, VIEW_HEIGHT, Arc::clone(&bridge)).expect("create surface");
    let (pixels, w, h) = surface.present_pixels();
    assert_eq!((w, h), (VIEW_WIDTH, VIEW_HEIGHT));
    assert_eq!(pixels.len(), (VIEW_WIDTH * VIEW_HEIGHT) as usize);
    // Satin-white hardware faceplate renders bright top chassis pixels, not blank black.
    assert!(pixels.iter().any(|&p| ((p >> 16) & 0xFF) > 0xE0));

    assert!(surface.on_timer(true));
    assert!(surface.on_mouse_move(80, 120, false));
    let down = surface.on_mouse_down(80, 120, false, false);
    assert!(down.dirty);
    assert!(surface.on_mouse_up());
    assert!(surface.load_file_into_selected_pad("/nonexistent/sample.wav"));
    assert!(surface.on_file_dropped(200, 120, "/nonexistent/sample.wav"));

    surface.resize(840, 560);
    let (pixels, w, h) = surface.present_pixels();
    assert_eq!((w, h), (840, 560));
    assert_eq!(pixels.len(), 840 * 560);

    // Extreme host dimensions clamp cleanly without overflowing pixel allocation.
    surface.resize(0, -100);
    let (pixels, w, h) = surface.present_pixels();
    assert_eq!((w, h), (1, 1));
    assert_eq!(pixels.len(), 1);
}

#[test]
fn slint_ctrl_hold_recording_commits_sidechain_audio_onto_pad() {
    let bridge = Arc::new(SharedAudioBridge::new());
    bridge.set_sample_rate(48_000.0);
    let mut surface =
        ViewSurface::new(VIEW_WIDTH, VIEW_HEIGHT, Arc::clone(&bridge)).expect("create surface");

    // Ctrl+press Pad 2 (row 0, col 1 inside left pad bank) starts recording.
    let down = surface.on_mouse_down(220, 125, true, false);
    assert!(down.dirty);
    assert!(bridge.is_recording());

    // Push simulated sidechain stereo audio from the audio thread.
    for _ in 0..256 {
        bridge.push_capture_frame(0.5, -0.5);
    }
    bridge.update_input_peak(0.5);
    assert!(surface.on_timer(true));
    let _ = surface.present_pixels();

    // Releasing mouse commits the recorded sample onto Pad 2.
    assert!(surface.on_mouse_up());
    assert!(!bridge.is_recording());

    let snap = bridge.snapshot_pads();
    assert_eq!(snap[1].name, "Rec 2");
    assert!(snap[1].is_recorded);
    let rec_buf = snap[1].buffer.as_ref().expect("recorded buffer committed");
    assert_eq!(rec_buf.len(), 256);
    assert!((rec_buf.left[0] - 0.5).abs() < 1e-6);
}

#[test]
fn slint_zone_bar_edge_resize_and_body_move_work() {
    let bridge = Arc::new(SharedAudioBridge::new());
    // Clear Pads 1..7 and widen Pad 0 to C2..C5 so the single row-0 zone bar spans x ~= 21..764.
    for idx in 1..NUM_PADS {
        bridge.clear_pad(idx);
    }
    bridge.update_pad_config(0, |c| {
        c.low_note = 36;
        c.root_note = 48;
        c.high_note = 72;
    });
    let mut surface =
        ViewSurface::new(VIEW_WIDTH, VIEW_HEIGHT, Arc::clone(&bridge)).expect("create surface");
    let _ = surface.present_pixels();

    // Row 0 zone bar spans y ~= 441..460, x ~= 21..764 on 1020x640.
    // Pad 0 starts at low=36 (C2), root=48 (C3), high=72 (C5).
    let bar_y = 450;

    // 0. Hovering different parts of the zone rail sets exact cursor modes.
    assert!(surface.on_mouse_move(850, bar_y, false));
    assert_eq!(surface.zone_cursor_mode(), 0); // empty rail -> default
    assert!(surface.on_mouse_move(300, bar_y, false));
    assert_eq!(surface.zone_cursor_mode(), 2); // bar body -> grab
    assert!(surface.on_mouse_move(758, bar_y, false));
    assert_eq!(surface.zone_cursor_mode(), 1); // bar right edge -> ew-resize
    assert!(surface.on_mouse_move(300, 480, false));
    assert_eq!(surface.zone_cursor_mode(), 0); // empty space below bar -> default

    // 1. Drag right edge rightward to extend high_note beyond C5 (72).
    assert!(surface.on_mouse_down(758, bar_y, false, false).dirty);
    assert!(surface.on_mouse_move(860, bar_y, false));
    assert!(surface.on_mouse_up());
    let after_resize = bridge.snapshot_pads()[0].config;
    assert!(
        after_resize.high_note > 72,
        "expected high_note > 72 after right-edge drag, got {}",
        after_resize.high_note
    );

    // 2. Drag center of bar rightward to shift low, root, and high together.
    let orig = after_resize;
    assert!(surface.on_mouse_down(300, bar_y, false, false).dirty);
    assert!(surface.on_mouse_move(380, bar_y, false));
    assert!(surface.on_mouse_up());
    let after_move = bridge.snapshot_pads()[0].config;
    assert!(after_move.low_note > orig.low_note);
    assert!(after_move.root_note > orig.root_note);
    assert!(after_move.high_note > orig.high_note);
    assert_eq!(
        after_move.high_note - after_move.low_note,
        orig.high_note - orig.low_note
    );
}

#[test]
fn slint_inline_pad_title_rename_enter_escape_and_pad_switch() {
    use slint::platform::Key;

    let bridge = Arc::new(SharedAudioBridge::new());
    let mut surface =
        ViewSurface::new(VIEW_WIDTH, VIEW_HEIGHT, Arc::clone(&bridge)).expect("create surface");
    let _ = surface.present_pixels();

    // Not editing initially: key events are not consumed (DAW shortcuts stay responsive).
    assert!(!surface.is_text_input_active());
    assert!(!surface.on_key_pressed("a"));

    // Click pad title above waveform (Inspector starts at x=318, y=46; header center y~=71).
    let title_x = 390;
    let title_y = 71;
    assert!(surface.on_mouse_down(title_x, title_y, false, false).dirty);
    assert!(surface.on_mouse_up());
    assert!(surface.is_text_input_active());

    // Type replacement name (initial name is selected on focus, so first char replaces it).
    for ch in ["R", "h", "o", "d", "e", "s"] {
        assert!(surface.on_key_pressed(ch));
        assert!(surface.on_key_released(ch));
    }

    // Timer tick mid-edit must not clobber the in-progress draft.
    let _ = surface.on_timer(false);
    assert!(surface.is_text_input_active());

    // Press Enter to save.
    let enter = String::from(char::from(Key::Return));
    assert!(surface.on_key_pressed(&enter));
    assert!(surface.on_key_released(&enter));
    assert!(!surface.is_text_input_active());
    assert_eq!(bridge.snapshot_pads()[0].name, "Rhodes");

    // Re-open title, type draft, press Escape -> restores previous name.
    assert!(surface.on_mouse_down(title_x, title_y, false, false).dirty);
    assert!(surface.on_mouse_up());
    assert!(surface.is_text_input_active());
    assert!(surface.on_key_pressed("X"));
    assert!(surface.on_key_released("X"));
    let esc = String::from(char::from(Key::Escape));
    assert!(surface.on_key_pressed(&esc));
    assert!(surface.on_key_released(&esc));
    assert!(!surface.is_text_input_active());
    assert_eq!(bridge.snapshot_pads()[0].name, "Rhodes");

    // Re-open title on Pad 1, type "Bass", then click Pad 2 -> commits "Bass" to Pad 1 before switching.
    assert!(surface.on_mouse_down(title_x, title_y, false, false).dirty);
    assert!(surface.on_mouse_up());
    assert!(surface.is_text_input_active());
    for ch in ["B", "a", "s", "s"] {
        assert!(surface.on_key_pressed(ch));
        assert!(surface.on_key_released(ch));
    }
    assert!(surface.on_mouse_down(220, 125, false, false).dirty);
    assert!(surface.on_mouse_up());
    assert!(!surface.is_text_input_active());
    let snap = bridge.snapshot_pads();
    assert_eq!(snap[0].name, "Bass");
    assert_eq!(snap[1].name, "Snare");

    // Re-open title on Pad 2, type "Snare", then click empty chassis -> commits on click-away.
    assert!(surface.on_mouse_down(title_x, title_y, false, false).dirty);
    assert!(surface.on_mouse_up());
    assert!(surface.is_text_input_active());
    for ch in ["S", "n", "a", "r", "e"] {
        assert!(surface.on_key_pressed(ch));
        assert!(surface.on_key_released(ch));
    }
    assert!(surface.on_mouse_down(500, 20, false, false).dirty);
    assert!(surface.on_mouse_up());
    assert!(!surface.is_text_input_active());
    assert_eq!(bridge.snapshot_pads()[1].name, "Snare");

    // Host window losing focus commits an active edit.
    assert!(surface.on_mouse_down(title_x, title_y, false, false).dirty);
    assert!(surface.on_mouse_up());
    assert!(surface.is_text_input_active());
    for ch in ["H", "a", "t"] {
        assert!(surface.on_key_pressed(ch));
        assert!(surface.on_key_released(ch));
    }
    assert!(surface.on_focus_lost());
    assert!(!surface.is_text_input_active());
    assert_eq!(bridge.snapshot_pads()[1].name, "Hat");
}

#[test]
fn slint_preset_dirty_indicator_factory_save_block_and_save_as_flow() {
    use slint::platform::Key;

    let bridge = Arc::new(SharedAudioBridge::new());
    let mut surface =
        ViewSurface::new(VIEW_WIDTH, VIEW_HEIGHT, Arc::clone(&bridge)).expect("create surface");
    let _ = surface.present_pixels();

    // 1. Starts clean on factory default preset.
    assert_eq!(surface.preset_name(), "Default Drumkit");
    assert!(surface.preset_is_factory());
    assert!(!surface.preset_modified());
    assert!(!surface.preset_menu_open());

    // 2. Tweaking a pad control (renaming Pad 1 via inline title editor) marks the preset modified.
    let title_x = 390;
    let title_y = 71;
    assert!(surface.on_mouse_down(title_x, title_y, false, false).dirty);
    assert!(surface.on_mouse_up());
    for ch in ["S", "u", "b"] {
        assert!(surface.on_key_pressed(ch));
        assert!(surface.on_key_released(ch));
    }
    let enter = String::from(char::from(Key::Return));
    assert!(surface.on_key_pressed(&enter));
    assert!(surface.on_key_released(&enter));
    assert!(surface.preset_modified());
    assert_eq!(bridge.snapshot_pads()[0].name, "Sub");

    // 3. Clicking Save while on the factory default preset is blocked and keeps dirty state.
    let save_x = 385;
    let bar_mid_y = 23;
    assert!(surface.on_mouse_down(save_x, bar_mid_y, false, false).dirty);
    assert!(surface.on_mouse_up());
    assert!(surface.preset_modified());
    assert!(surface.preset_is_factory());

    // 4. Clicking Save As opens inline naming inside the preset OLED bar.
    let save_as_x = 444;
    assert!(
        surface
            .on_mouse_down(save_as_x, bar_mid_y, false, false)
            .dirty
    );
    assert!(surface.on_mouse_up());
    assert!(surface.is_text_input_active());

    for ch in ["F", "u", "n", "k", " ", "K", "i", "t"] {
        assert!(surface.on_key_pressed(ch));
        assert!(surface.on_key_released(ch));
    }
    assert!(surface.on_key_pressed(&enter));
    assert!(surface.on_key_released(&enter));
    assert!(!surface.is_text_input_active());
    assert_eq!(surface.preset_name(), "Funk Kit");
    assert!(!surface.preset_is_factory());
    assert!(!surface.preset_modified());

    // 5. Modifying the user preset lights the dirty indicator, and Save clears it.
    assert!(surface.on_mouse_down(title_x, title_y, false, false).dirty);
    assert!(surface.on_mouse_up());
    for ch in ["8", "0", "8"] {
        assert!(surface.on_key_pressed(ch));
        assert!(surface.on_key_released(ch));
    }
    assert!(surface.on_key_pressed(&enter));
    assert!(surface.on_key_released(&enter));
    assert!(surface.preset_modified());

    assert!(surface.on_mouse_down(save_x, bar_mid_y, false, false).dirty);
    assert!(surface.on_mouse_up());
    assert!(!surface.preset_modified());

    // 6. Stepping back to Default Drumkit restores original "Kick" pad name from backend.
    let prev_x = 125;
    assert!(surface.on_mouse_down(prev_x, bar_mid_y, false, false).dirty);
    assert!(surface.on_mouse_up());
    assert_eq!(surface.preset_name(), "Default Drumkit");
    assert!(surface.preset_is_factory());
    assert!(!surface.preset_modified());
    assert_eq!(bridge.snapshot_pads()[0].name, "Kick");

    // 7. Opening and dismissing the preset dropdown overlay works cleanly.
    let oled_x = 230;
    assert!(surface.on_mouse_down(oled_x, bar_mid_y, false, false).dirty);
    assert!(surface.on_mouse_up());
    assert!(surface.preset_menu_open());

    // Click outside the menu on empty chassis to dismiss it.
    assert!(surface.on_mouse_down(700, 200, false, false).dirty);
    assert!(surface.on_mouse_up());
    assert!(!surface.preset_menu_open());
}

#[test]
fn slint_sidechain_led_syncs_with_aux_bus_and_opens_help_url() {
    use std::cell::RefCell;
    use std::rc::Rc;

    let bridge = Arc::new(SharedAudioBridge::new());
    bridge.set_diag_input_active(1, false);
    let mut surface =
        ViewSurface::new(VIEW_WIDTH, VIEW_HEIGHT, Arc::clone(&bridge)).expect("create surface");
    let opened: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let opened_cb = Rc::clone(&opened);
    surface.set_url_opener(move |url| opened_cb.borrow_mut().push(url.to_string()));
    let _ = surface.present_pixels();

    // Starts dark when aux bus 1 is inactive; idle timer reports no change.
    assert!(!surface.sidechain_active());
    assert!(!surface.on_timer(false));

    // Clicking SIDECHAIN LED while dark opens the wiki help page.
    let led_x = 885;
    let bar_mid_y = 23;
    assert!(surface.on_mouse_down(led_x, bar_mid_y, false, false).dirty);
    assert!(surface.on_mouse_up());
    assert_eq!(opened.borrow().as_slice(), &[SIDECHAIN_HELP_URL]);

    // Host activating aux bus 1 flips sidechain_active on the next timer tick.
    bridge.set_diag_input_active(1, true);
    assert!(surface.on_timer(false));
    assert!(surface.sidechain_active());
    assert!(!surface.on_timer(false));

    // Clicking SIDECHAIN LED while green also opens the wiki help page.
    assert!(surface.on_mouse_down(led_x, bar_mid_y, false, false).dirty);
    assert!(surface.on_mouse_up());
    assert_eq!(
        opened.borrow().as_slice(),
        &[SIDECHAIN_HELP_URL, SIDECHAIN_HELP_URL]
    );

    // Main input bus 0 toggling does not affect the aux bus 1 indicator.
    bridge.set_diag_input_active(0, false);
    assert!(!surface.on_timer(false));
    assert!(surface.sidechain_active());

    // Host deactivating aux bus 1 flips sidechain_active back to dark on the next tick.
    bridge.set_diag_input_active(1, false);
    assert!(surface.on_timer(false));
    assert!(!surface.sidechain_active());
}

#[test]
fn slint_recording_waveform_led_blinks_at_about_2hz_and_resets_on_stop() {
    let bridge = Arc::new(SharedAudioBridge::new());
    let mut surface =
        ViewSurface::new(VIEW_WIDTH, VIEW_HEIGHT, Arc::clone(&bridge)).expect("create surface");
    let _ = surface.present_pixels();

    // Idle: recording and blink LED are off.
    assert!(!surface.recording());
    assert!(!surface.recording_blink_on());
    assert!(!surface.on_timer(false));
    assert!(!surface.recording_blink_on());

    // Start recording Pad 1 via Ctrl+click: LED turns on immediately.
    assert!(surface.on_mouse_down(80, 125, true, false).dirty);
    assert!(surface.recording());
    assert!(surface.recording_blink_on());

    // At 40ms per tick, 6 ticks = 240ms half-period (480ms full cycle ~= 2.08 Hz).
    for _ in 0..5 {
        assert!(surface.on_timer(true));
        assert!(surface.recording_blink_on());
    }
    assert!(surface.on_timer(true));
    assert!(!surface.recording_blink_on());

    for _ in 0..5 {
        assert!(surface.on_timer(true));
        assert!(!surface.recording_blink_on());
    }
    assert!(surface.on_timer(true));
    assert!(surface.recording_blink_on());

    // Advance into the off half-cycle, then release -> recording and LED turn off.
    for _ in 0..6 {
        assert!(surface.on_timer(true));
    }
    assert!(!surface.recording_blink_on());
    assert!(surface.on_mouse_up());
    assert!(!surface.recording());
    assert!(!surface.recording_blink_on());

    // Starting a new recording resets blink phase to lit immediately.
    assert!(surface.on_mouse_down(80, 125, true, false).dirty);
    assert!(surface.recording());
    assert!(surface.recording_blink_on());
    assert!(surface.on_mouse_up());
}

#[test]
fn sidechain_click_reentrant_timer_does_not_panic() {
    use std::cell::RefCell;
    use std::rc::Rc;

    let bridge = Arc::new(SharedAudioBridge::new());
    let mut surface =
        ViewSurface::new(VIEW_WIDTH, VIEW_HEIGHT, Arc::clone(&bridge)).expect("create surface");
    let state_handle = surface.state_handle();
    let reentered = Rc::new(RefCell::new(false));
    let reentered_cb = Rc::clone(&reentered);
    surface.set_url_opener(move |_url| {
        // Simulates Win32 ShellExecuteW pumping WM_TIMER on the UI thread before returning.
        let _ = state_handle.borrow_mut().on_timer(false);
        *reentered_cb.borrow_mut() = true;
    });
    let _ = surface.present_pixels();

    assert!(surface.on_mouse_down(885, 23, false, false).dirty);
    assert!(surface.on_mouse_up());
    assert!(*reentered.borrow());
}

#[test]
fn view_surface_defers_sidechain_url_open_until_after_mouse_up() {
    let bridge = Arc::new(SharedAudioBridge::new());
    let mut surface =
        ViewSurface::new(VIEW_WIDTH, VIEW_HEIGHT, Arc::clone(&bridge)).expect("create surface");
    let _ = surface.present_pixels();

    assert!(!surface.has_pending_url());
    assert_eq!(surface.take_pending_url(), None);

    // Clicking SIDECHAIN queues the URL instead of invoking OS APIs inside Slint dispatch_event.
    assert!(surface.on_mouse_down(885, 23, false, false).dirty);
    assert!(!surface.has_pending_url());
    assert!(surface.on_mouse_up());
    assert!(surface.has_pending_url());
    assert_eq!(surface.take_pending_url(), Some(SIDECHAIN_HELP_URL));
    assert!(!surface.has_pending_url());
    assert_eq!(surface.take_pending_url(), None);
}

#[test]
fn standalone_audio_popover_binds_devices_and_updates_routing_state() {
    use crate::preview_audio::{
        AudioBackend, AudioBackendError, AudioDeviceInfo, PreviewAudioHost, RunningStream,
    };

    struct StubBackend;
    impl AudioBackend for StubBackend {
        fn list_outputs(&self) -> Vec<AudioDeviceInfo> {
            vec![AudioDeviceInfo {
                id: "out.0".into(),
                name: "Headphones".into(),
                detail: "48.0 kHz".into(),
                sample_rate_hz: Some(48_000),
            }]
        }
        fn list_inputs(&self) -> Vec<AudioDeviceInfo> {
            vec![AudioDeviceInfo {
                id: "in.0".into(),
                name: "Line In".into(),
                detail: "44.1 kHz".into(),
                sample_rate_hz: Some(44_100),
            }]
        }
        fn start_output(
            &self,
            _device_id: Option<&str>,
            _bridge: Arc<SharedAudioBridge>,
        ) -> Result<RunningStream, AudioBackendError> {
            Ok(RunningStream::new(48_000, ()))
        }
        fn start_input(
            &self,
            _device_id: Option<&str>,
            _bridge: Arc<SharedAudioBridge>,
        ) -> Result<RunningStream, AudioBackendError> {
            Ok(RunningStream::new(44_100, ()))
        }
    }

    platform::ensure_software_platform();
    let bridge = Arc::new(SharedAudioBridge::new());
    let window = SamplerWindow::new().expect("create window");
    let _adapter = platform::take_last_created_window();
    let _ui = bind_window(
        &window,
        Arc::clone(&bridge),
        UrlOpenMode::Deferred { pending: None },
    );

    let host = Rc::new(RefCell::new(PreviewAudioHost::new(
        Arc::clone(&bridge),
        StubBackend,
    )));
    bind_standalone_audio(&window, Rc::clone(&host));

    assert!(window.get_standalone_mode());
    assert_eq!(window.get_audio_outputs().row_count(), 3);
    assert_eq!(window.get_audio_inputs().row_count(), 4);
    assert!(!window.get_audio_output_active());
    assert!(!window.get_sidechain_active());

    window.invoke_audio_output_select(2);
    assert!(window.get_audio_output_active());
    assert_eq!(window.get_audio_rate_text().as_str(), "48.0 kHz");

    window.invoke_audio_input_select(1); // Test Synth
    assert!(window.get_sidechain_active());

    window.invoke_audio_input_select(0); // Off
    assert!(!window.get_sidechain_active());

    window.invoke_audio_refresh_devices();
    assert_eq!(window.get_audio_outputs().row_count(), 3);
}

#[test]
fn view_surface_reports_cursor_across_controls_keyzones_and_mouse_leave() {
    let bridge = Arc::new(SharedAudioBridge::new());
    for idx in 1..NUM_PADS {
        bridge.clear_pad(idx);
    }
    bridge.update_pad_config(0, |c| {
        c.low_note = 36;
        c.root_note = 48;
        c.high_note = 72;
    });
    let mut surface =
        ViewSurface::new(VIEW_WIDTH, VIEW_HEIGHT, Arc::clone(&bridge)).expect("create surface");
    let _ = surface.present_pixels();

    // Starts default before pointer motion.
    assert_eq!(surface.cursor(), UiCursor::Default);

    // Controls across the faceplate report their declared Slint mouse-cursor.
    assert!(surface.on_mouse_move(500, 20, false));
    assert_eq!(surface.cursor(), UiCursor::Default);

    assert!(surface.on_mouse_move(80, 125, false));
    assert_eq!(surface.cursor(), UiCursor::Pointer);

    // Factory default preset keeps Save disabled -> not-allowed.
    assert!(surface.on_mouse_move(385, 23, false));
    assert_eq!(surface.cursor(), UiCursor::NotAllowed);

    // Inline pad title -> text cursor.
    assert!(surface.on_mouse_move(390, 71, false));
    assert_eq!(surface.cursor(), UiCursor::Text);

    // Waveform trim screen -> ew-resize.
    assert!(surface.on_mouse_move(520, 140, false));
    assert_eq!(surface.cursor(), UiCursor::EwResize);

    // ADSR screen -> grab on hover.
    assert!(surface.on_mouse_move(450, 230, false));
    assert_eq!(surface.cursor(), UiCursor::Grab);

    // Attack rotary knob -> ns-resize.
    assert!(surface.on_mouse_move(370, 315, false));
    assert_eq!(surface.cursor(), UiCursor::NsResize);

    // Keyzone bar hover, edge resize, and immediate grab -> grabbing -> grab transitions.
    let bar_y = 450;
    assert!(surface.on_mouse_move(850, bar_y, false));
    assert_eq!(surface.cursor(), UiCursor::Default);

    assert!(surface.on_mouse_move(300, bar_y, false));
    assert_eq!(surface.cursor(), UiCursor::Grab);

    assert!(surface.on_mouse_down(300, bar_y, false, false).dirty);
    assert_eq!(surface.cursor(), UiCursor::Grabbing);

    assert!(surface.on_mouse_up());
    assert_eq!(surface.cursor(), UiCursor::Grab);

    assert!(surface.on_mouse_move(758, bar_y, false));
    assert_eq!(surface.cursor(), UiCursor::EwResize);

    assert!(surface.on_mouse_down(758, bar_y, false, false).dirty);
    assert_eq!(surface.cursor(), UiCursor::EwResize);

    assert!(surface.on_mouse_up());
    assert_eq!(surface.cursor(), UiCursor::EwResize);

    // Moving straight off the zone rail onto a piano key preserves the piano's pointer cursor.
    assert!(surface.on_mouse_move(40, 560, false));
    assert_eq!(surface.cursor(), UiCursor::Pointer);

    // Dragging a zone bar off the rail and releasing outside does not leave zone hover stuck.
    assert!(surface.on_mouse_move(300, bar_y, false));
    assert_eq!(surface.cursor(), UiCursor::Grab);
    assert!(surface.on_mouse_down(300, bar_y, false, false).dirty);
    assert_eq!(surface.cursor(), UiCursor::Grabbing);
    assert!(surface.on_mouse_move(80, 125, false));
    assert_eq!(surface.cursor(), UiCursor::Grabbing);
    assert!(surface.on_mouse_up());
    assert!(surface.on_mouse_move(80, 125, false));
    assert_eq!(surface.cursor(), UiCursor::Pointer);

    // Leaving the window resets hover and returns the cursor to default.
    assert!(surface.on_mouse_leave());
    assert_eq!(surface.cursor(), UiCursor::Default);
}
