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
    assert!(
        surface.status_text().to_lowercase().contains("read-only"),
        "expected read-only status, got {}",
        surface.status_text()
    );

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
    assert!(surface.status_text().contains("Funk Kit"));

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
