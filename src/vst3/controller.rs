//! `IEditController` and `IProcessContextRequirements` COM implementations.

use std::ffi::{CStr, c_void};
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use super::abi::{
    FUnknown, IBStream, K_INVALID_ARGUMENT, K_PARAM_CAN_AUTOMATE, K_RESULT_FALSE, K_RESULT_OK,
    ParamId, ParamValue, ParameterInfo, String128, TResult, copy_utf16,
};
use super::component::read_state_stream;
use super::plugin::{PARAM_GAIN_ID, from_controller};
use super::view::SamplerView;
use crate::bridge::DEFAULT_GAIN;

pub(super) unsafe extern "system" fn ctrl_initialize(
    this: *mut c_void,
    _context: *mut c_void,
) -> TResult {
    // SAFETY: `this` is a live `IEditController` pointer.
    let plugin = unsafe { &*from_controller(this) };
    plugin.initialized.store(true, Ordering::Release);
    K_RESULT_OK
}

pub(super) unsafe extern "system" fn ctrl_terminate(this: *mut c_void) -> TResult {
    // SAFETY: `this` is a live `IEditController` pointer.
    let plugin = unsafe { &*from_controller(this) };
    plugin.release_component_handler();
    K_RESULT_OK
}

pub(super) unsafe extern "system" fn ctrl_set_component_state(
    this: *mut c_void,
    state: *mut IBStream,
) -> TResult {
    if state.is_null() {
        return K_RESULT_OK;
    }
    // SAFETY: `this` is a live `IEditController` pointer and `state` is non-null.
    unsafe { read_state_stream(&*from_controller(this), state) }
}

pub(super) unsafe extern "system" fn ctrl_set_state(
    _this: *mut c_void,
    _state: *mut IBStream,
) -> TResult {
    K_RESULT_OK
}

pub(super) unsafe extern "system" fn ctrl_get_state(
    _this: *mut c_void,
    _state: *mut IBStream,
) -> TResult {
    K_RESULT_OK
}

pub(super) unsafe extern "system" fn ctrl_get_parameter_count(_this: *mut c_void) -> i32 {
    1
}

pub(super) unsafe extern "system" fn ctrl_get_parameter_info(
    _this: *mut c_void,
    param_index: i32,
    info: *mut ParameterInfo,
) -> TResult {
    if info.is_null() || param_index != 0 {
        return K_INVALID_ARGUMENT;
    }
    // SAFETY: `info` was checked non-null and points to writable host memory.
    let out = unsafe { &mut *info };
    out.id = PARAM_GAIN_ID;
    copy_utf16(&mut out.title, "Master Gain");
    copy_utf16(&mut out.short_title, "Master");
    copy_utf16(&mut out.units, "%");
    out.step_count = 0;
    out.default_normalized_value = DEFAULT_GAIN;
    out.unit_id = 0;
    out.flags = K_PARAM_CAN_AUTOMATE;
    K_RESULT_OK
}

fn format_percent_utf16(value_normalized: ParamValue, dst: &mut String128) {
    dst.fill(0);
    let pct = (value_normalized.clamp(0.0, 1.0) * 100.0).round() as u32;
    let mut digits = [0u16; 3];
    let mut count = 0;
    let mut n = pct;
    if n == 0 {
        digits[0] = u16::from(b'0');
        count = 1;
    } else {
        while n > 0 && count < digits.len() {
            digits[count] = u16::from(b'0') + u16::try_from(n % 10).unwrap_or(0);
            n /= 10;
            count += 1;
        }
    }
    for i in 0..count {
        dst[i] = digits[count - 1 - i];
    }
}

pub(super) unsafe extern "system" fn ctrl_get_param_string_by_value(
    _this: *mut c_void,
    id: ParamId,
    value_normalized: ParamValue,
    string: *mut String128,
) -> TResult {
    if string.is_null() || id != PARAM_GAIN_ID {
        return K_INVALID_ARGUMENT;
    }
    // SAFETY: `string` was checked non-null and points to a writable `String128`.
    let dst = unsafe { &mut *string };
    format_percent_utf16(value_normalized, dst);
    K_RESULT_OK
}

pub(super) unsafe extern "system" fn ctrl_get_param_value_by_string(
    _this: *mut c_void,
    id: ParamId,
    string: *mut u16,
    value_normalized: *mut ParamValue,
) -> TResult {
    if string.is_null() || value_normalized.is_null() || id != PARAM_GAIN_ID {
        return K_INVALID_ARGUMENT;
    }
    let mut len = 0;
    while len < 128 {
        // SAFETY: Host passes a null-terminated UTF-16 string up to 128 code units.
        let ch = unsafe { *string.add(len) };
        if ch == 0 {
            break;
        }
        len += 1;
    }
    // SAFETY: `len` code units were scanned up to the null terminator within `string`.
    let utf16 = unsafe { std::slice::from_raw_parts(string, len) };
    let parsed = String::from_utf16_lossy(utf16);
    let trimmed = parsed.trim().trim_end_matches('%').trim();
    match trimmed.parse::<f64>() {
        Ok(v) if v.is_finite() => {
            // SAFETY: `value_normalized` was checked non-null and points to writable host memory.
            unsafe { *value_normalized = (v / 100.0).clamp(0.0, 1.0) };
            K_RESULT_OK
        }
        _ => K_RESULT_FALSE,
    }
}

pub(super) unsafe extern "system" fn ctrl_normalized_param_to_plain(
    _this: *mut c_void,
    _id: ParamId,
    value_normalized: ParamValue,
) -> ParamValue {
    value_normalized.clamp(0.0, 1.0) * 100.0
}

pub(super) unsafe extern "system" fn ctrl_plain_param_to_normalized(
    _this: *mut c_void,
    _id: ParamId,
    plain_value: ParamValue,
) -> ParamValue {
    (plain_value / 100.0).clamp(0.0, 1.0)
}

pub(super) unsafe extern "system" fn ctrl_get_param_normalized(
    this: *mut c_void,
    id: ParamId,
) -> ParamValue {
    if id != PARAM_GAIN_ID {
        return 0.0;
    }
    // SAFETY: `this` is a live `IEditController` pointer.
    unsafe { (*from_controller(this)).gain() }
}

pub(super) unsafe extern "system" fn ctrl_set_param_normalized(
    this: *mut c_void,
    id: ParamId,
    value: ParamValue,
) -> TResult {
    if id != PARAM_GAIN_ID {
        return K_INVALID_ARGUMENT;
    }
    // SAFETY: `this` is a live `IEditController` pointer.
    unsafe { (*from_controller(this)).set_gain(value) };
    K_RESULT_OK
}

pub(super) unsafe extern "system" fn ctrl_set_component_handler(
    this: *mut c_void,
    handler: *mut FUnknown,
) -> TResult {
    // SAFETY: `this` is a live `IEditController` pointer.
    let plugin = unsafe { &*from_controller(this) };
    if !handler.is_null() {
        // SAFETY: Non-null `handler` is a valid host `IComponentHandler` (`FUnknown`) pointer.
        unsafe { ((*(*handler).vtable).add_ref)(handler.cast::<c_void>()) };
    }
    let old = plugin.component_handler.swap(handler, Ordering::AcqRel);
    if !old.is_null() {
        // SAFETY: `old` was previously retained via `add_ref` and is uniquely owned here.
        unsafe { ((*(*old).vtable).release)(old.cast::<c_void>()) };
    }
    K_RESULT_OK
}

pub(super) unsafe extern "system" fn ctrl_create_view(
    this: *mut c_void,
    name: *const u8,
) -> *mut c_void {
    if name.is_null() {
        return ptr::null_mut();
    }
    // SAFETY: Host passes a null-terminated view type string (typically `"editor"`).
    let requested = unsafe { CStr::from_ptr(name.cast()) };
    if requested.to_bytes() != b"editor" {
        return ptr::null_mut();
    }
    // SAFETY: `this` is a live `IEditController` pointer.
    let plugin = unsafe { &*from_controller(this) };
    SamplerView::create(Arc::clone(&plugin.bridge))
}

pub(super) unsafe extern "system" fn ctx_get_process_context_requirements(
    _this: *mut c_void,
) -> u32 {
    0
}
