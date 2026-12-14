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
