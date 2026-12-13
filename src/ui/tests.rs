use super::*;
use crate::draw::Framebuffer;

#[test]
fn stage3_controls_toggles_zones_and_load_button_work() {
    let bridge = Arc::new(SharedAudioBridge::new());
    let mut ui = SamplerUi::new(Arc::clone(&bridge));
    ui.resize(VIEW_WIDTH, VIEW_HEIGHT);
    let mut fb = Framebuffer::new(VIEW_WIDTH as usize, VIEW_HEIGHT as usize);

    // Clicking Load requests the native file dialog.
    let load_rect = ui.load_btn_rect();
    let res = ui.on_mouse_down(load_rect.x + 5, load_rect.y + 5, false, false);
    assert!(res.open_file_dialog);

    // Toggling Pitch track flips pad 0's pitch_track setting.
    let pitch_rect = ui.pitch_toggle_rect();
    assert!(
        ui.on_mouse_down(pitch_rect.x + 5, pitch_rect.y + 5, false, false)
            .dirty
    );
    assert!(!bridge.snapshot_pads()[0].config.pitch_track);

    // Dragging right edge of zone bar changes pad 0's high_note.
    let bars = ui.compute_zone_bars();
    assert_eq!(bars.len(), 1);
    let bar = bars[0].bar_rect;
    assert!(
        ui.on_mouse_down(bar.x + bar.w - 2, bar.y + 4, false, false)
            .dirty
    );
    assert!(ui.on_mouse_move(bar.x + bar.w + 80, bar.y + 4, false));
    assert!(ui.on_mouse_up());
    assert!(bridge.snapshot_pads()[0].config.high_note > 72);

    // Shift-clicking a piano key updates root_note.
    let c4_rect = ui.piano_key_rect(60);
    assert!(
        ui.on_mouse_down(c4_rect.x + 4, c4_rect.y + c4_rect.h - 10, false, true)
            .dirty
    );
    assert_eq!(bridge.snapshot_pads()[0].config.root_note, 60);

    // Clear pad & load error path stay safe.
    assert!(ui.load_file_into_selected_pad("/nonexistent/sample.wav"));
    assert!(ui.on_file_dropped(40, 100, "/nonexistent/sample.wav"));
    assert!(ui.set_ctrl_held(true));

    ui.render(&mut fb);
    assert!(fb.pixels().contains(&PAD_COLORS[0]));
}

#[test]
fn ctrl_hold_recording_captures_sidechain_audio_onto_pad() {
    let bridge = Arc::new(SharedAudioBridge::new());
    bridge.set_sample_rate(48_000.0);
    let mut ui = SamplerUi::new(Arc::clone(&bridge));
    let mut fb = Framebuffer::new(VIEW_WIDTH as usize, VIEW_HEIGHT as usize);

    // Ctrl+press Pad 2 (index 1) starts recording.
    let pad2 = ui.pad_rect(1);
    assert!(
        ui.on_mouse_down(pad2.x + 10, pad2.y + 10, true, false)
            .dirty
    );
    assert!(bridge.is_recording());

    // Simulate audio thread pushing stereo sidechain frames while held.
    for _ in 0..256 {
        bridge.push_capture_frame(0.5, -0.5);
    }
    bridge.update_input_peak(0.5);
    assert!(ui.on_timer(true));
    ui.render(&mut fb);

    // Releasing mouse commits recorded SampleBuffer onto Pad 2.
    assert!(ui.on_mouse_up());
    assert!(!bridge.is_recording());

    let snap = bridge.snapshot_pads();
    assert_eq!(snap[1].name, "Rec 2");
    assert!(snap[1].is_recorded);
    let rec_buf = snap[1].buffer.as_ref().expect("recorded buffer committed");
    assert_eq!(rec_buf.len(), 256);
    assert!((rec_buf.left[0] - 0.5).abs() < 1e-6);
}

#[test]
fn view_surface_renders_resizes_and_forwards_events() {
    let bridge = Arc::new(SharedAudioBridge::new());
    let mut surface = ViewSurface::new(VIEW_WIDTH, VIEW_HEIGHT, bridge);
    let (pixels, w, h) = surface.present_pixels();
    assert_eq!((w, h), (VIEW_WIDTH, VIEW_HEIGHT));
    assert!(pixels.contains(&PAD_COLORS[0]));

    assert!(surface.on_timer(true));
    assert!(surface.on_mouse_move(40, 100, false));
    let down = surface.on_mouse_down(40, 100, false, false);
    assert!(down.dirty);
    assert!(surface.on_mouse_up());
    assert!(surface.load_file_into_selected_pad("/nonexistent/sample.wav"));
    assert!(surface.on_file_dropped(40, 100, "/nonexistent/sample.wav"));

    surface.resize(800, 500);
    let (pixels, w, h) = surface.present_pixels();
    assert_eq!((w, h), (800, 500));
    assert_eq!(pixels.len(), 800 * 500);
}
