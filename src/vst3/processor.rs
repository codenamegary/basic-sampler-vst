//! `IAudioProcessor` implementation with generic 32/64-bit sample rendering and sidechain capture.

use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::Ordering;

use super::abi::{
    AudioBusBuffers, AudioChannelBuffers, Event, IEventList, IParameterChanges, K_ARR_STEREO,
    K_BUS_INPUT, K_BUS_OUTPUT, K_EVENT_NOTE_OFF, K_EVENT_NOTE_ON, K_INVALID_ARGUMENT,
    K_RESULT_FALSE, K_RESULT_OK, K_RESULT_TRUE, K_SAMPLE_32, K_SAMPLE_64, ProcessData,
    ProcessSetup, SpeakerArrangement, TBool, TResult,
};
use super::plugin::{PARAM_GAIN_ID, SamplerPlugin, from_processor};
use crate::bridge::UiNoteEvent;
use crate::sampler::SamplerEngine;

/// Static-dispatch sample abstraction eliminating duplicated `f32`/`f64` process loops.
trait Sample: Copy {
    fn from_f64(v: f64) -> Self;
    fn to_f32(self) -> f32;
    fn is_nonzero(self) -> bool;
    fn mono_mix(l: Self, r: Self) -> Self;
    /// # Safety
    /// Caller must ensure `channel_buffers` matches `Self` (`K_SAMPLE_32` for `f32`, `K_SAMPLE_64` for `f64`).
    unsafe fn select_buffers(channel_buffers: AudioChannelBuffers) -> *mut *mut Self;
}

impl Sample for f32 {
    #[inline]
    fn from_f64(v: f64) -> Self {
        v as f32
    }
    #[inline]
    fn to_f32(self) -> f32 {
        self
    }
    #[inline]
    fn is_nonzero(self) -> bool {
        self != 0.0
    }
    #[inline]
    fn mono_mix(l: Self, r: Self) -> Self {
        0.5 * (l + r)
    }
    #[inline]
    unsafe fn select_buffers(channel_buffers: AudioChannelBuffers) -> *mut *mut Self {
        // SAFETY: Caller verified `symbolic_sample_size == K_SAMPLE_32`.
        unsafe { channel_buffers.buffers32 }
    }
}

impl Sample for f64 {
    #[inline]
    fn from_f64(v: f64) -> Self {
        v
    }
    #[inline]
    fn to_f32(self) -> f32 {
        self as f32
    }
    #[inline]
    fn is_nonzero(self) -> bool {
        self != 0.0
    }
    #[inline]
    fn mono_mix(l: Self, r: Self) -> Self {
        0.5 * (l + r)
    }
    #[inline]
    unsafe fn select_buffers(channel_buffers: AudioChannelBuffers) -> *mut *mut Self {
        // SAFETY: Caller verified `symbolic_sample_size == K_SAMPLE_64`.
        unsafe { channel_buffers.buffers64 }
    }
}

pub(super) unsafe extern "system" fn proc_set_bus_arrangements(
    this: *mut c_void,
    inputs: *mut SpeakerArrangement,
    num_ins: i32,
    outputs: *mut SpeakerArrangement,
    num_outs: i32,
) -> TResult {
    // SAFETY: `this` is a live `IAudioProcessor` pointer.
    let plugin = unsafe { &*from_processor(this) };

    let mut accepted = num_outs == 1 && !outputs.is_null();
    if accepted {
        // SAFETY: `num_outs == 1` and `outputs` is non-null per host contract.
        let req_out = unsafe { *outputs };
        let out_ch = req_out.count_ones();
        if out_ch == 1 || out_ch == 2 {
            plugin.output_arrangement.store(req_out, Ordering::Relaxed);
        } else {
            plugin
                .output_arrangement
                .store(K_ARR_STEREO, Ordering::Relaxed);
            accepted = false;
        }
    }

    if (0..=2).contains(&num_ins) {
        if !inputs.is_null() {
            let count = usize::try_from(num_ins).unwrap_or(0);
            for i in 0..count {
                // SAFETY: `i < num_ins` and `inputs` is non-null per host contract.
                let req_in = unsafe { *inputs.add(i) };
                let in_ch = req_in.count_ones();
                if in_ch == 1 || in_ch == 2 {
                    plugin.input_arrangements[i].store(req_in, Ordering::Relaxed);
                } else if in_ch == 0 {
                    plugin.input_arrangements[i].store(K_ARR_STEREO, Ordering::Relaxed);
                } else {
                    plugin.input_arrangements[i].store(K_ARR_STEREO, Ordering::Relaxed);
                    accepted = false;
                }
            }
        }
    } else {
        accepted = false;
    }

    if accepted {
        K_RESULT_TRUE
    } else {
        K_RESULT_FALSE
    }
}

pub(super) unsafe extern "system" fn proc_get_bus_arrangement(
    this: *mut c_void,
    dir: i32,
    index: i32,
    arr: *mut SpeakerArrangement,
) -> TResult {
    if arr.is_null() {
        return K_INVALID_ARGUMENT;
    }
    // SAFETY: `this` is a live `IAudioProcessor` pointer and `arr` is non-null.
    let plugin = unsafe { &*from_processor(this) };
    let current = match (dir, index) {
        (K_BUS_INPUT, 0 | 1) => {
            let idx = usize::try_from(index).unwrap_or(0);
            plugin.input_arrangements[idx].load(Ordering::Relaxed)
        }
        (K_BUS_OUTPUT, 0) => plugin.output_arrangement.load(Ordering::Relaxed),
        _ => return K_INVALID_ARGUMENT,
    };
    // SAFETY: `arr` was checked non-null and points to writable host memory.
    unsafe { *arr = current };
    K_RESULT_OK
}

pub(super) unsafe extern "system" fn proc_can_process_sample_size(
    _this: *mut c_void,
    symbolic_sample_size: i32,
) -> TResult {
    if symbolic_sample_size == K_SAMPLE_32 || symbolic_sample_size == K_SAMPLE_64 {
        K_RESULT_TRUE
    } else {
        K_RESULT_FALSE
    }
}

pub(super) unsafe extern "system" fn proc_get_latency_samples(_this: *mut c_void) -> u32 {
    0
}

pub(super) unsafe extern "system" fn proc_setup_processing(
    this: *mut c_void,
    setup: *mut ProcessSetup,
) -> TResult {
    if setup.is_null() {
        return K_INVALID_ARGUMENT;
    }
    // SAFETY: `this` is a live `IAudioProcessor` pointer, `setup` is non-null, and VST3
    // guarantees `setupProcessing` is called while deactivated (no concurrent `process()`).
    let (plugin, audio, sample_rate) = unsafe {
        let plugin = &*from_processor(this);
        (plugin, &mut *plugin.audio.get(), (*setup).sample_rate)
    };
    plugin.bridge.set_sample_rate(sample_rate);
    audio.engine.set_sample_rate(sample_rate);
    audio.engine.reset();
    K_RESULT_OK
}

pub(super) unsafe extern "system" fn proc_set_processing(
    this: *mut c_void,
    state: TBool,
) -> TResult {
    if state == 0 {
        // SAFETY: `this` is a live `IAudioProcessor` pointer and `process()` is not active
        // during `setProcessing(false)` per VST3 threading rules.
        unsafe { (*(*from_processor(this)).audio.get()).engine.reset() };
    }
    K_RESULT_OK
}

pub(super) unsafe extern "system" fn proc_process(
    this: *mut c_void,
    data_ptr: *mut ProcessData,
) -> TResult {
    if data_ptr.is_null() {
        return K_INVALID_ARGUMENT;
    }
    // SAFETY: `this` is a live `IAudioProcessor` pointer and `data_ptr` is non-null.
    let (plugin, data) = unsafe { (&*from_processor(this), &*data_ptr) };

    if !data.input_parameter_changes.is_null() {
        // SAFETY: `input_parameter_changes` is a valid host `IParameterChanges` COM pointer.
        unsafe { apply_parameter_changes(plugin, data.input_parameter_changes) };
    }

    let Ok(sample_count) = usize::try_from(data.num_samples) else {
        return K_RESULT_OK;
    };
    if sample_count == 0 {
        return K_RESULT_OK;
    }

    // Capture incoming sidechain audio lock-free whenever an input bus is supplied.
    if data.num_inputs > 0 && !data.inputs.is_null() {
        // SAFETY: `num_inputs > 0` and `inputs` is non-null per host contract.
        unsafe { capture_sidechain_input(plugin, data, sample_count) };
    } else {
        plugin.bridge.update_input_diag(data.num_inputs, 0, 0);
        plugin.bridge.update_input_peak(0.0);
    }

    if data.num_outputs <= 0 || data.outputs.is_null() {
        return K_RESULT_OK;
    }

    // SAFETY: `num_outputs > 0` and `outputs` is non-null per host contract.
    let out_bus = unsafe { &mut *data.outputs };
    let Ok(num_channels) = usize::try_from(out_bus.num_channels) else {
        return K_RESULT_OK;
    };
    if num_channels == 0 {
        return K_RESULT_OK;
    }

    // SAFETY: VST3 guarantees `process()` runs exclusively on the audio thread while active.
    let audio = unsafe { &mut *plugin.audio.get() };
    plugin
        .bridge
        .try_sync_audio(&mut audio.synced_revision, &mut audio.engine);
    let engine = &mut audio.engine;

    // Drain any interactive note/pad triggers queued by the native plugin UI.
    while let Some(ev) = plugin.bridge.pop_note_event() {
        match ev {
            UiNoteEvent::NoteOn { pitch, velocity } => {
                engine.note_on(0, pitch, velocity, 0.0, -1);
            }
            UiNoteEvent::NoteOff { pitch } => {
                engine.note_off(0, pitch, -1);
            }
            UiNoteEvent::PadOn { pad_idx, velocity } => {
                engine.trigger_pad_direct(pad_idx, velocity);
            }
            UiNoteEvent::PadOff { pad_idx } => {
                engine.release_pad_direct(pad_idx);
            }
            UiNoteEvent::AllNotesOff => {
                engine.reset();
            }
        }
    }

    let gain = plugin.gain();
    let event_list = if plugin.event_bus_active.load(Ordering::Relaxed) {
        data.input_events
    } else {
        ptr::null_mut()
    };
    let output_active = plugin.output_bus_active.load(Ordering::Relaxed);

    let any_nonzero = if data.symbolic_sample_size == K_SAMPLE_32 {
        // SAFETY: `symbolic_sample_size == K_SAMPLE_32` selects `f32` channel buffers.
        unsafe {
            render_output_block::<f32>(
                engine,
                out_bus,
                num_channels,
                data.num_samples,
                event_list,
                gain,
                output_active,
            )
        }
    } else if data.symbolic_sample_size == K_SAMPLE_64 {
        // SAFETY: `symbolic_sample_size == K_SAMPLE_64` selects `f64` channel buffers.
        unsafe {
            render_output_block::<f64>(
                engine,
                out_bus,
                num_channels,
                data.num_samples,
                event_list,
                gain,
                output_active,
            )
        }
    } else {
        false
    };

    out_bus.silence_flags = if any_nonzero {
        0
    } else {
        (1u64 << num_channels.min(63)) - 1
    };

    K_RESULT_OK
}

unsafe fn render_output_block<S: Sample>(
    engine: &mut SamplerEngine,
    out_bus: &AudioBusBuffers,
    num_channels: usize,
    num_samples: i32,
    event_list: *mut IEventList,
    gain: f64,
    output_active: bool,
) -> bool {
    let event_count = if !event_list.is_null() {
        // SAFETY: `event_list` is a valid host `IEventList` COM pointer.
        unsafe { ((*(*event_list).vtable).get_event_count)(event_list).max(0) }
    } else {
        0
    };
    let mut next_event_idx: i32 = 0;
    let mut next_event = Event::default();
    // SAFETY: `event_list` is either null (handled) or a valid host `IEventList`.
    let mut has_next_event = unsafe {
        fetch_event(
            event_list,
            event_count,
            &mut next_event_idx,
            &mut next_event,
        )
    };

    // SAFETY: Caller verified `out_bus.channel_buffers` matches `S`.
    let ch_ptrs = unsafe { S::select_buffers(out_bus.channel_buffers) };
    let mut any_nonzero = false;

    for i in 0..num_samples {
        while has_next_event && next_event.sample_offset <= i {
            // SAFETY: `next_event` was populated by the host with a matching `event_type`.
            unsafe { dispatch_event(engine, &next_event) };
            // SAFETY: `event_list` remains valid for the duration of `process()`.
            has_next_event = unsafe {
                fetch_event(
                    event_list,
                    event_count,
                    &mut next_event_idx,
                    &mut next_event,
                )
            };
        }

        let (sl, sr) = if output_active {
            let (l, r) = engine.next_frame(gain);
            (S::from_f64(l), S::from_f64(r))
        } else {
            (S::from_f64(0.0), S::from_f64(0.0))
        };
        if sl.is_nonzero() || sr.is_nonzero() {
            any_nonzero = true;
        }
        if !ch_ptrs.is_null() {
            let sample_idx = usize::try_from(i).unwrap_or(0);
            for ch in 0..num_channels {
                let val = if ch == 0 {
                    if num_channels == 1 {
                        S::mono_mix(sl, sr)
                    } else {
                        sl
                    }
                } else {
                    sr
                };
                // SAFETY: `ch < num_channels` and `sample_idx < num_samples` within host buffers.
                unsafe {
                    let buf = *ch_ptrs.add(ch);
                    if !buf.is_null() {
                        *buf.add(sample_idx) = val;
                    }
                }
            }
        }
    }

    while has_next_event {
        // SAFETY: `next_event` was populated by the host with a matching `event_type`.
        unsafe { dispatch_event(engine, &next_event) };
        // SAFETY: `event_list` remains valid for the duration of `process()`.
        has_next_event = unsafe {
            fetch_event(
                event_list,
                event_count,
                &mut next_event_idx,
                &mut next_event,
            )
        };
    }

    any_nonzero
}

unsafe fn capture_sidechain_input(plugin: &SamplerPlugin, data: &ProcessData, sample_count: usize) {
    let bus_count = usize::try_from(data.num_inputs).unwrap_or(0).min(2);
    let mut total_ch: i32 = 0;
    let mut combined_sil: u64 = 0;
    let mut buses: [Option<&AudioBusBuffers>; 2] = [None, None];
    let mut valid_buses = 0usize;

    for bus_idx in 0..bus_count {
        // SAFETY: `bus_idx < data.num_inputs` and `data.inputs` is non-null per host contract.
        let candidate = unsafe { &*data.inputs.add(bus_idx) };
        if candidate.num_channels > 0 {
            total_ch = total_ch.saturating_add(candidate.num_channels);
            combined_sil |= (candidate.silence_flags & 0xF) << (bus_idx * 4);
            buses[valid_buses] = Some(candidate);
            valid_buses += 1;
        }
    }

    plugin
        .bridge
        .update_input_diag(data.num_inputs, total_ch, combined_sil);
    if valid_buses == 0 {
        plugin.bridge.update_input_peak(0.0);
        return;
    }

    let peak = if data.symbolic_sample_size == K_SAMPLE_32 {
        // SAFETY: `symbolic_sample_size == K_SAMPLE_32` selects `f32` channel buffers.
        unsafe { capture_buses::<f32>(plugin, &buses[..valid_buses], sample_count) }
    } else if data.symbolic_sample_size == K_SAMPLE_64 {
        // SAFETY: `symbolic_sample_size == K_SAMPLE_64` selects `f64` channel buffers.
        unsafe { capture_buses::<f64>(plugin, &buses[..valid_buses], sample_count) }
    } else {
        0.0
    };

    plugin.bridge.update_input_peak(peak);
}

unsafe fn capture_buses<S: Sample>(
    plugin: &SamplerPlugin,
    buses: &[Option<&AudioBusBuffers>],
    sample_count: usize,
) -> f32 {
    let mut pairs: [(*const S, *const S); 2] = [(ptr::null(), ptr::null()); 2];
    let mut pair_count = 0usize;

    for bus in buses.iter().flatten() {
        let Ok(in_ch) = usize::try_from(bus.num_channels) else {
            continue;
        };
        // SAFETY: Caller verified `bus.channel_buffers` matches `S`.
        let ch_ptrs = unsafe { S::select_buffers(bus.channel_buffers) };
        if ch_ptrs.is_null() || in_ch == 0 {
            continue;
        }
        // SAFETY: `in_ch >= 1` guarantees channel 0 pointer is readable.
        let ptr_l: *const S = unsafe { *ch_ptrs };
        if ptr_l.is_null() {
            continue;
        }
        let ptr_r: *const S = if in_ch >= 2 {
            // SAFETY: `in_ch >= 2` guarantees channel 1 pointer is readable.
            let r = unsafe { *ch_ptrs.add(1) };
            if r.is_null() { ptr_l } else { r }
        } else {
            ptr_l
        };
        pairs[pair_count] = (ptr_l, ptr_r);
        pair_count += 1;
    }

    if pair_count == 0 {
        return 0.0;
    }

    let recording = plugin.bridge.is_recording();
    let mut peak = 0.0_f32;
    for i in 0..sample_count {
        let mut sl = 0.0_f32;
        let mut sr = 0.0_f32;
        for &(ptr_l, ptr_r) in pairs.iter().take(pair_count) {
            // SAFETY: `ptr_l`/`ptr_r` are non-null and valid for `sample_count` samples.
            let (l_raw, r_raw) = unsafe { (*ptr_l.add(i), *ptr_r.add(i)) };
            sl += l_raw.to_f32();
            sr += r_raw.to_f32();
        }
        peak = peak.max(sl.abs()).max(sr.abs());
        if recording {
            plugin.bridge.push_capture_frame(sl, sr);
        }
    }
    peak
}

unsafe fn apply_parameter_changes(plugin: &SamplerPlugin, param_changes: *mut IParameterChanges) {
    // SAFETY: Caller guarantees `param_changes` is a non-null host `IParameterChanges`.
    let vtable = unsafe { &*(*param_changes).vtable };
    // SAFETY: `param_changes` is valid and `vtable.get_parameter_count` matches COM ABI.
    let param_count = unsafe { (vtable.get_parameter_count)(param_changes) };
    for p in 0..param_count {
        // SAFETY: `p < param_count` is within bounds for `get_parameter_data`.
        let queue = unsafe { (vtable.get_parameter_data)(param_changes, p) };
        if queue.is_null() {
            continue;
        }
        // SAFETY: Non-null `queue` returned by host has a valid `IParamValueQueueVTable`.
        let qv = unsafe { &*(*queue).vtable };
        // SAFETY: `queue` is valid for the duration of `process()`.
        if unsafe { (qv.get_parameter_id)(queue) } == PARAM_GAIN_ID {
            // SAFETY: `queue` is valid for `get_point_count`.
            let point_count = unsafe { (qv.get_point_count)(queue) };
            if point_count > 0 {
                let mut offset = 0;
                let mut value = 0.0;
                // SAFETY: `point_count - 1` is a valid index in `queue`.
                let res =
                    unsafe { (qv.get_point)(queue, point_count - 1, &mut offset, &mut value) };
                if res == K_RESULT_OK {
                    plugin.set_gain(value);
                }
            }
        }
    }
}

unsafe fn fetch_event(
    event_list: *mut IEventList,
    event_count: i32,
    next_idx: &mut i32,
    out: &mut Event,
) -> bool {
    if event_list.is_null() || *next_idx >= event_count {
        return false;
    }
    let idx = *next_idx;
    *next_idx += 1;
    *out = Event::default();
    // SAFETY: `event_list` is non-null and `idx < event_count`.
    unsafe { ((*(*event_list).vtable).get_event)(event_list, idx, out) == K_RESULT_OK }
}

unsafe fn dispatch_event(engine: &mut SamplerEngine, event: &Event) {
    match event.event_type {
        K_EVENT_NOTE_ON => {
            // SAFETY: `event_type == K_EVENT_NOTE_ON` selects `data.note_on`.
            let n = unsafe { event.data.note_on };
            engine.note_on(n.channel, n.pitch, n.velocity, n.tuning, n.note_id);
        }
        K_EVENT_NOTE_OFF => {
            // SAFETY: `event_type == K_EVENT_NOTE_OFF` selects `data.note_off`.
            let n = unsafe { event.data.note_off };
            engine.note_off(n.channel, n.pitch, n.note_id);
        }
        _ => {}
    }
}

pub(super) unsafe extern "system" fn proc_get_tail_samples(_this: *mut c_void) -> u32 {
    0
}
