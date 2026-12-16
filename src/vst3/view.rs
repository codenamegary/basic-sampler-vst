//! OS-agnostic VST3 `IPlugView` COM wrapper delegating to `crate::platform::NativeWindow`.

use std::cell::UnsafeCell;
use std::ffi::{CStr, c_void};
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use slint::platform::Key;

use super::abi::{
    FUnknownVTable, IID_FUNKNOWN, IID_IPLUG_VIEW, IPlugViewVTable, K_INVALID_ARGUMENT,
    K_NO_INTERFACE, K_RESULT_FALSE, K_RESULT_OK, K_RESULT_TRUE, TBool, TResult, ViewRect, uid_eq,
};
use crate::bridge::SharedAudioBridge;
use crate::platform::{NativeWindow, is_platform_type_supported};
use crate::ui::{VIEW_HEIGHT, VIEW_WIDTH};

struct ViewInner {
    width: i32,
    height: i32,
    frame: *mut c_void,
    window: Option<NativeWindow>,
}

#[repr(C)]
pub(super) struct SamplerView {
    vtable: *const IPlugViewVTable,
    ref_count: AtomicU32,
    bridge: Arc<SharedAudioBridge>,
    inner: UnsafeCell<ViewInner>,
}

// SAFETY: VST3 specifies all `IPlugView` methods are called exclusively on the host UI thread.
unsafe impl Send for SamplerView {}
// SAFETY: `ref_count` is atomic, `bridge` is `Sync`, and `inner` is UI-thread-only per VST3 spec.
unsafe impl Sync for SamplerView {}

impl SamplerView {
    pub(super) fn create(bridge: Arc<SharedAudioBridge>) -> *mut c_void {
        let view = Box::new(Self {
            vtable: &PLUG_VIEW_VTABLE,
            ref_count: AtomicU32::new(1),
            bridge,
            inner: UnsafeCell::new(ViewInner {
                width: VIEW_WIDTH,
                height: VIEW_HEIGHT,
                frame: ptr::null_mut(),
                window: None,
            }),
        });
        Box::into_raw(view).cast::<c_void>()
    }
}

#[inline]
fn from_view(this: *mut c_void) -> *mut SamplerView {
    this.cast::<SamplerView>()
}

fn is_supported_platform(platform_type: *const u8) -> bool {
    if platform_type.is_null() {
        return false;
    }
    // SAFETY: Host passes a null-terminated ASCII platform identifier string
    // (e.g. `"HWND"`, `"X11EmbedWindowID"`, `"NSView"`).
    let cstr = unsafe { CStr::from_ptr(platform_type.cast()) };
    is_platform_type_supported(cstr.to_bytes())
}

unsafe extern "system" fn view_query_interface(
    this: *mut c_void,
    iid: *const u8,
    obj: *mut *mut c_void,
) -> TResult {
    if obj.is_null() || iid.is_null() {
        return K_INVALID_ARGUMENT;
    }
    // SAFETY: `iid` is non-null and points to a 16-byte VST3 TUID per COM contract.
    let supported = unsafe { uid_eq(iid, &IID_FUNKNOWN) || uid_eq(iid, &IID_IPLUG_VIEW) };
    if supported {
        // SAFETY: `this` is a live `SamplerView` and `obj` is non-null.
        unsafe {
            view_add_ref(this);
            *obj = this;
        }
        K_RESULT_OK
    } else {
        // SAFETY: `obj` was checked non-null.
        unsafe { *obj = ptr::null_mut() };
        K_NO_INTERFACE
    }
}

unsafe extern "system" fn view_add_ref(this: *mut c_void) -> u32 {
    // SAFETY: `this` is a live `SamplerView` allocated via `Box::into_raw`.
    unsafe { (*from_view(this)).ref_count.fetch_add(1, Ordering::Relaxed) + 1 }
}

unsafe extern "system" fn view_release(this: *mut c_void) -> u32 {
    let view = from_view(this);
    // SAFETY: `view` is a live `SamplerView` allocated via `Box::into_raw`.
    let prev = unsafe { (*view).ref_count.fetch_sub(1, Ordering::Release) };
    if prev == 1 {
        std::sync::atomic::fence(Ordering::Acquire);
        // SAFETY: Reference count reached zero and acquire fence grants unique ownership.
        unsafe { drop(Box::from_raw(view)) };
        0
    } else {
        prev - 1
    }
}

unsafe extern "system" fn view_is_platform_type_supported(
    _this: *mut c_void,
    platform_type: *const u8,
) -> TResult {
    if is_supported_platform(platform_type) {
        K_RESULT_TRUE
    } else {
        K_RESULT_FALSE
    }
}

unsafe extern "system" fn view_attached(
    this: *mut c_void,
    parent: *mut c_void,
    platform_type: *const u8,
) -> TResult {
    if parent.is_null() || !is_supported_platform(platform_type) {
        return K_INVALID_ARGUMENT;
    }

    // SAFETY: `this` is a live `SamplerView` called on the UI thread.
    let view = unsafe { &*from_view(this) };
    // SAFETY: `inner` is UI-thread-only per VST3 `IPlugView` contract.
    let inner = unsafe { &mut *view.inner.get() };
    inner.window = NativeWindow::create(
        parent,
        inner.frame,
        inner.width,
        inner.height,
        Arc::clone(&view.bridge),
    );
    if inner.window.is_some() {
        K_RESULT_OK
    } else {
        K_RESULT_FALSE
    }
}

unsafe extern "system" fn view_removed(this: *mut c_void) -> TResult {
    // SAFETY: `this` is a live `SamplerView` called on the UI thread.
    let view = unsafe { &*from_view(this) };
    // SAFETY: `inner` is UI-thread-only per VST3 `IPlugView` contract.
    let inner = unsafe { &mut *view.inner.get() };
    if let Some(mut win) = inner.window.take() {
        win.destroy();
    }
    K_RESULT_OK
}

unsafe extern "system" fn view_on_wheel(_this: *mut c_void, _distance: f32) -> TResult {
    K_RESULT_FALSE
}

const VST3_MOD_ALT: i16 = 1 << 1;

fn vst3_key_to_slint_text(key: u16, key_code: i16) -> Option<String> {
    let mapped = match key_code {
        1 => Some(Key::Backspace),
        2 => Some(Key::Tab),
        4 | 19 => Some(Key::Return),
        6 => Some(Key::Escape),
        7 => return Some(String::from(" ")),
        9 => Some(Key::End),
        10 => Some(Key::Home),
        11 => Some(Key::LeftArrow),
        13 => Some(Key::RightArrow),
        22 => Some(Key::Delete),
        24..=33 => {
            let digit = u8::try_from(key_code - 24).ok()?;
            return Some(String::from(char::from(b'0' + digit)));
        }
        _ => None,
    };
    if let Some(k) = mapped {
        return Some(String::from(char::from(k)));
    }
    match key {
        0 => None,
        0x08 => Some(String::from(char::from(Key::Backspace))),
        0x09 => Some(String::from(char::from(Key::Tab))),
        0x0D => Some(String::from(char::from(Key::Return))),
        0x1B => Some(String::from(char::from(Key::Escape))),
        0x7F => Some(String::from(char::from(Key::Delete))),
        code => char::from_u32(u32::from(code))
            .filter(|c| !c.is_control())
            .map(String::from),
    }
}

const fn should_trap_unmapped_vst3_key(text_input_active: bool, modifiers: i16) -> bool {
    text_input_active && (modifiers & VST3_MOD_ALT) == 0
}

unsafe extern "system" fn view_on_key_down(
    this: *mut c_void,
    key: u16,
    key_code: i16,
    modifiers: i16,
) -> TResult {
    // SAFETY: `this` is a live `SamplerView` called on the UI thread.
    let inner = unsafe { &mut *(*from_view(this)).inner.get() };
    if let Some(ref mut win) = inner.window {
        if let Some(text) = vst3_key_to_slint_text(key, key_code)
            && win.on_key_pressed(&text)
        {
            return K_RESULT_TRUE;
        }
        if should_trap_unmapped_vst3_key(win.is_text_input_active(), modifiers) {
            return K_RESULT_TRUE;
        }
    }
    // Return K_RESULT_FALSE when idle so DAW transport/shortcut keys stay responsive.
    K_RESULT_FALSE
}

unsafe extern "system" fn view_on_key_up(
    this: *mut c_void,
    key: u16,
    key_code: i16,
    modifiers: i16,
) -> TResult {
    // SAFETY: `this` is a live `SamplerView` called on the UI thread.
    let inner = unsafe { &mut *(*from_view(this)).inner.get() };
    if let Some(ref mut win) = inner.window {
        if let Some(text) = vst3_key_to_slint_text(key, key_code)
            && win.on_key_released(&text)
        {
            return K_RESULT_TRUE;
        }
        if should_trap_unmapped_vst3_key(win.is_text_input_active(), modifiers) {
            return K_RESULT_TRUE;
        }
    }
    K_RESULT_FALSE
}

unsafe extern "system" fn view_get_size(this: *mut c_void, size: *mut ViewRect) -> TResult {
    if size.is_null() {
        return K_INVALID_ARGUMENT;
    }
    // SAFETY: `this` is a live `SamplerView` and `size` is a valid writable host struct.
    let (w, h) = unsafe {
        let inner = &*(*from_view(this)).inner.get();
        (inner.width, inner.height)
    };
    // SAFETY: `size` was checked non-null.
    unsafe {
        (*size).left = 0;
        (*size).top = 0;
        (*size).right = w;
        (*size).bottom = h;
    }
    K_RESULT_OK
}

unsafe extern "system" fn view_on_size(this: *mut c_void, new_size: *mut ViewRect) -> TResult {
    if new_size.is_null() {
        return K_INVALID_ARGUMENT;
    }
    // SAFETY: `new_size` was checked non-null and points to a valid host `ViewRect`.
    let rect = unsafe { *new_size };
    let w = (rect.right - rect.left).max(1);
    let h = (rect.bottom - rect.top).max(1);

    // SAFETY: `this` is a live `SamplerView` called on the UI thread.
    let inner = unsafe { &mut *(*from_view(this)).inner.get() };
    inner.width = w;
    inner.height = h;
    if let Some(ref mut win) = inner.window {
        win.resize(w, h);
    }
    K_RESULT_OK
}

unsafe extern "system" fn view_on_focus(this: *mut c_void, state: TBool) -> TResult {
    if state == 0 {
        // SAFETY: `this` is a live `SamplerView` called on the UI thread.
        let inner = unsafe { &mut *(*from_view(this)).inner.get() };
        if let Some(ref mut win) = inner.window {
            win.on_focus_lost();
        }
    }
    K_RESULT_OK
}

unsafe extern "system" fn view_set_frame(this: *mut c_void, frame: *mut c_void) -> TResult {
    // SAFETY: `this` is a live `SamplerView` called on the UI thread.
    // Per Steinberg VST3 spec, `IPlugView` stores `IPlugFrame` without calling `addRef`.
    unsafe {
        (*(*from_view(this)).inner.get()).frame = frame;
    }
    K_RESULT_OK
}

unsafe extern "system" fn view_can_resize(_this: *mut c_void) -> TResult {
    K_RESULT_FALSE
}

unsafe extern "system" fn view_check_size_constraint(
    _this: *mut c_void,
    rect: *mut ViewRect,
) -> TResult {
    if rect.is_null() {
        return K_INVALID_ARGUMENT;
    }
    // SAFETY: `rect` was checked non-null and points to writable host memory.
    unsafe {
        (*rect).right = (*rect).left + VIEW_WIDTH;
        (*rect).bottom = (*rect).top + VIEW_HEIGHT;
    }
    K_RESULT_OK
}

static PLUG_VIEW_VTABLE: IPlugViewVTable = IPlugViewVTable {
    base: FUnknownVTable {
        query_interface: view_query_interface,
        add_ref: view_add_ref,
        release: view_release,
    },
    is_platform_type_supported: view_is_platform_type_supported,
    attached: view_attached,
    removed: view_removed,
    on_wheel: view_on_wheel,
    on_key_down: view_on_key_down,
    on_key_up: view_on_key_up,
    get_size: view_get_size,
    on_size: view_on_size,
    on_focus: view_on_focus,
    set_frame: view_set_frame,
    can_resize: view_can_resize,
    check_size_constraint: view_check_size_constraint,
};

#[cfg(test)]
mod tests {
    use super::*;
    use slint::platform::Key;

    #[test]
    fn maps_vst3_virtual_keys_and_characters_to_slint_text() {
        assert_eq!(
            vst3_key_to_slint_text(0, 4).as_deref(),
            Some(String::from(char::from(Key::Return)).as_str())
        );
        assert_eq!(
            vst3_key_to_slint_text(0, 19).as_deref(),
            Some(String::from(char::from(Key::Return)).as_str())
        );
        assert_eq!(
            vst3_key_to_slint_text(0, 6).as_deref(),
            Some(String::from(char::from(Key::Escape)).as_str())
        );
        assert_eq!(
            vst3_key_to_slint_text(0, 1).as_deref(),
            Some(String::from(char::from(Key::Backspace)).as_str())
        );
        assert_eq!(
            vst3_key_to_slint_text(0, 11).as_deref(),
            Some(String::from(char::from(Key::LeftArrow)).as_str())
        );
        assert_eq!(
            vst3_key_to_slint_text(0, 22).as_deref(),
            Some(String::from(char::from(Key::Delete)).as_str())
        );
        assert_eq!(vst3_key_to_slint_text(0, 7).as_deref(), Some(" "));
        assert_eq!(vst3_key_to_slint_text(0, 24).as_deref(), Some("0"));
        assert_eq!(vst3_key_to_slint_text(0, 33).as_deref(), Some("9"));
        assert_eq!(
            vst3_key_to_slint_text(u16::from(b'K'), 0).as_deref(),
            Some("K")
        );
        assert_eq!(vst3_key_to_slint_text(0, 0), None);

        assert!(!should_trap_unmapped_vst3_key(false, 0));
        assert!(should_trap_unmapped_vst3_key(true, 0));
        assert!(!should_trap_unmapped_vst3_key(true, VST3_MOD_ALT));
    }
}
