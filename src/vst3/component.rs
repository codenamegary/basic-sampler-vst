//! `IPluginBase` / `IComponent` lifecycle, bus declarations, and `IBStream` state persistence.

use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::Ordering;

use super::abi::{
    BusInfo, IBStream, K_BUS_AUX, K_BUS_DEFAULT_ACTIVE, K_BUS_INPUT, K_BUS_MAIN, K_BUS_OUTPUT,
    K_INVALID_ARGUMENT, K_MEDIA_AUDIO, K_MEDIA_EVENT, K_NOT_IMPLEMENTED, K_RESULT_FALSE,
    K_RESULT_OK, RoutingInfo, TBool, TResult, copy_utf16,
};
use super::plugin::{SamplerPlugin, from_component};

pub(super) unsafe extern "system" fn comp_initialize(
    this: *mut c_void,
    _context: *mut c_void,
) -> TResult {
    // SAFETY: `this` is a live `IComponent` pointer.
    let plugin = unsafe { &*from_component(this) };
    plugin.initialized.store(true, Ordering::Release);
    K_RESULT_OK
}

pub(super) unsafe extern "system" fn comp_terminate(this: *mut c_void) -> TResult {
    // SAFETY: `this` is a live `IComponent` pointer.
    let plugin = unsafe { &*from_component(this) };
    plugin.initialized.store(false, Ordering::Release);
    plugin.active.store(false, Ordering::Release);
    plugin.release_component_handler();
    K_RESULT_OK
}

pub(super) unsafe extern "system" fn comp_get_controller_class_id(
    _this: *mut c_void,
    class_id: *mut u8,
) -> TResult {
    if !class_id.is_null() {
        // SAFETY: Host provides a 16-byte writable `TUID` buffer per VST3 spec.
        unsafe { ptr::write_bytes(class_id, 0, 16) };
    }
    K_NOT_IMPLEMENTED
}

pub(super) unsafe extern "system" fn comp_set_io_mode(_this: *mut c_void, _mode: i32) -> TResult {
    K_RESULT_OK
}

pub(super) unsafe extern "system" fn comp_get_bus_count(
    _this: *mut c_void,
    media_type: i32,
    dir: i32,
) -> i32 {
    match (media_type, dir) {
        (K_MEDIA_AUDIO, K_BUS_INPUT) => 2,
        (K_MEDIA_AUDIO, K_BUS_OUTPUT) | (K_MEDIA_EVENT, K_BUS_INPUT) => 1,
        _ => 0,
    }
}

pub(super) unsafe extern "system" fn comp_get_bus_info(
    this: *mut c_void,
    media_type: i32,
    dir: i32,
    index: i32,
    bus: *mut BusInfo,
) -> TResult {
    if bus.is_null() {
        return K_INVALID_ARGUMENT;
    }
    // SAFETY: `this` is a live `IComponent` pointer and `bus` is a valid host output struct.
    let (plugin, out) = unsafe { (&*from_component(this), &mut *bus) };
    match (media_type, dir, index) {
        (K_MEDIA_AUDIO, K_BUS_INPUT, 0) => {
            out.media_type = K_MEDIA_AUDIO;
            out.direction = K_BUS_INPUT;
            out.channel_count = plugin.input_channel_count(0);
            copy_utf16(&mut out.name, "Audio In");
            out.bus_type = K_BUS_MAIN;
            out.flags = K_BUS_DEFAULT_ACTIVE;
            K_RESULT_OK
        }
        (K_MEDIA_AUDIO, K_BUS_INPUT, 1) => {
            out.media_type = K_MEDIA_AUDIO;
            out.direction = K_BUS_INPUT;
            out.channel_count = plugin.input_channel_count(1);
            copy_utf16(&mut out.name, "Sidechain In");
            out.bus_type = K_BUS_AUX;
            out.flags = K_BUS_DEFAULT_ACTIVE;
            K_RESULT_OK
        }
        (K_MEDIA_AUDIO, K_BUS_OUTPUT, 0) => {
            out.media_type = K_MEDIA_AUDIO;
            out.direction = K_BUS_OUTPUT;
            out.channel_count = plugin.output_channel_count();
            copy_utf16(&mut out.name, "Main Out");
            out.bus_type = K_BUS_MAIN;
            out.flags = K_BUS_DEFAULT_ACTIVE;
            K_RESULT_OK
        }
        (K_MEDIA_EVENT, K_BUS_INPUT, 0) => {
            out.media_type = K_MEDIA_EVENT;
            out.direction = K_BUS_INPUT;
            out.channel_count = 16;
            copy_utf16(&mut out.name, "MIDI In");
            out.bus_type = K_BUS_MAIN;
            out.flags = K_BUS_DEFAULT_ACTIVE;
            K_RESULT_OK
        }
        _ => K_INVALID_ARGUMENT,
    }
}

pub(super) unsafe extern "system" fn comp_get_routing_info(
    _this: *mut c_void,
    in_info: *mut RoutingInfo,
    out_info: *mut RoutingInfo,
) -> TResult {
    if in_info.is_null() || out_info.is_null() {
        return K_INVALID_ARGUMENT;
    }
    // SAFETY: Both `in_info` and `out_info` were checked non-null and are valid host structs.
    let (input, output) = unsafe { (&*in_info, &mut *out_info) };
    if input.media_type == K_MEDIA_EVENT && input.bus_index == 0 {
        output.media_type = K_MEDIA_AUDIO;
        output.bus_index = 0;
        output.channel = -1;
        K_RESULT_OK
    } else {
        K_RESULT_FALSE
    }
}

pub(super) unsafe extern "system" fn comp_activate_bus(
    this: *mut c_void,
    media_type: i32,
    dir: i32,
    index: i32,
    state: TBool,
) -> TResult {
    // SAFETY: `this` is a live `IComponent` pointer.
    let plugin = unsafe { &*from_component(this) };
    let enabled = state != 0;
    match (media_type, dir, index) {
        (K_MEDIA_AUDIO, K_BUS_INPUT, 0 | 1) => {
            let idx = usize::try_from(index).unwrap_or(0);
            plugin.input_bus_active[idx].store(enabled, Ordering::Relaxed);
            plugin.bridge.set_diag_input_active(idx, enabled);
            K_RESULT_OK
        }
        (K_MEDIA_AUDIO, K_BUS_OUTPUT, 0) => {
            plugin.output_bus_active.store(enabled, Ordering::Relaxed);
            K_RESULT_OK
        }
        (K_MEDIA_EVENT, K_BUS_INPUT, 0) => {
            plugin.event_bus_active.store(enabled, Ordering::Relaxed);
            K_RESULT_OK
        }
        _ => K_INVALID_ARGUMENT,
    }
}

pub(super) unsafe extern "system" fn comp_set_active(this: *mut c_void, state: TBool) -> TResult {
    // SAFETY: `this` is a live `IComponent` pointer.
    let plugin = unsafe { &*from_component(this) };
    let active = state != 0;
    plugin.active.store(active, Ordering::Release);
    if !active {
        // SAFETY: VST3 guarantees `process()` is not running when `setActive(false)` is called.
        unsafe { (*plugin.audio.get()).engine.reset() };
    }
    K_RESULT_OK
}

pub(super) unsafe fn read_state_stream(plugin: &SamplerPlugin, stream: *mut IBStream) -> TResult {
    if stream.is_null() {
        return K_INVALID_ARGUMENT;
    }
    let mut all_bytes = Vec::new();
    let mut chunk = [0u8; 512];
    loop {
        let mut bytes_read: i32 = 0;
        // SAFETY: `stream` is a non-null host `IBStream` pointer with a valid vtable.
        let res = unsafe {
            ((*(*stream).vtable).read)(
                stream,
                chunk.as_mut_ptr().cast::<c_void>(),
                i32::try_from(chunk.len()).unwrap_or(512),
                &mut bytes_read,
            )
        };
        if res != K_RESULT_OK || bytes_read <= 0 {
            break;
        }
        let n = usize::try_from(bytes_read).unwrap_or(0).min(chunk.len());
        all_bytes.extend_from_slice(&chunk[..n]);
        if all_bytes.len() >= 64_000_000 {
            break;
        }
    }
    if !all_bytes.is_empty() {
        plugin.bridge.restore_state(&all_bytes);
    }
    K_RESULT_OK
}

unsafe fn write_state_stream(plugin: &SamplerPlugin, stream: *mut IBStream) -> TResult {
    if stream.is_null() {
        return K_INVALID_ARGUMENT;
    }
    let bytes = plugin.bridge.serialize_state();
    let Ok(len) = i32::try_from(bytes.len()) else {
        return K_INVALID_ARGUMENT;
    };
    let mut bytes_written: i32 = 0;
    // SAFETY: `stream` is a non-null host `IBStream` pointer with a valid vtable.
    unsafe {
        ((*(*stream).vtable).write)(
            stream,
            bytes.as_ptr().cast::<c_void>(),
            len,
            &mut bytes_written,
        )
    }
}

pub(super) unsafe extern "system" fn comp_set_state(
    this: *mut c_void,
    state: *mut IBStream,
) -> TResult {
    // SAFETY: `this` is a live `IComponent` pointer and `state` is a host `IBStream` pointer.
    unsafe { read_state_stream(&*from_component(this), state) }
}

pub(super) unsafe extern "system" fn comp_get_state(
    this: *mut c_void,
    state: *mut IBStream,
) -> TResult {
    // SAFETY: `this` is a live `IComponent` pointer and `state` is a host `IBStream` pointer.
    unsafe { write_state_stream(&*from_component(this), state) }
}
