//! VST3 `IPlugView` COM implementation attaching the native Win32 child window.

use std::cell::UnsafeCell;
use std::ffi::{CStr, c_void};
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use crate::ui::{SharedAudioBridge, VIEW_HEIGHT, VIEW_WIDTH};
use crate::vst3::{
    FUnknownVTable, IID_FUNKNOWN, IID_IPLUG_VIEW, IPlugViewVTable, K_INVALID_ARGUMENT,
    K_NO_INTERFACE, K_RESULT_FALSE, K_RESULT_OK, K_RESULT_TRUE, TBool, TResult, ViewRect, uid_eq,
};

#[cfg(target_os = "windows")]
use crate::win32::NativeWindow;

struct ViewInner {
    width: i32,
    height: i32,
    frame: *mut c_void,
    #[cfg(target_os = "windows")]
    window: Option<NativeWindow>,
}

#[repr(C)]
pub(crate) struct SamplerView {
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
    pub(crate) fn create(bridge: Arc<SharedAudioBridge>) -> *mut c_void {
        let view = Box::new(Self {
            vtable: &PLUG_VIEW_VTABLE,
            ref_count: AtomicU32::new(1),
            bridge,
            inner: UnsafeCell::new(ViewInner {
                width: VIEW_WIDTH,
                height: VIEW_HEIGHT,
                frame: ptr::null_mut(),
                #[cfg(target_os = "windows")]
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

fn is_hwnd_type(platform_type: *const u8) -> bool {
    if platform_type.is_null() {
        return false;
    }
    // SAFETY: Host passes a null-terminated ASCII platform identifier string (e.g. `"HWND"`).
    let cstr = unsafe { CStr::from_ptr(platform_type.cast()) };
    cstr.to_bytes() == b"HWND"
}

unsafe extern "system" fn view_is_platform_type_supported(
    _this: *mut c_void,
    platform_type: *const u8,
) -> TResult {
    if cfg!(target_os = "windows") && is_hwnd_type(platform_type) {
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
    if parent.is_null() || !is_hwnd_type(platform_type) {
        return K_INVALID_ARGUMENT;
    }

    #[cfg(target_os = "windows")]
    {
        // SAFETY: `this` is a live `SamplerView` called on the UI thread.
        let view = unsafe { &*from_view(this) };
        // SAFETY: `inner` is UI-thread-only per VST3 `IPlugView` contract.
        let inner = unsafe { &mut *view.inner.get() };
        inner.window =
            NativeWindow::create(parent, inner.width, inner.height, Arc::clone(&view.bridge));
        if inner.window.is_some() {
            K_RESULT_OK
        } else {
            K_RESULT_FALSE
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = this;
        K_RESULT_FALSE
    }
}

unsafe extern "system" fn view_removed(this: *mut c_void) -> TResult {
    #[cfg(target_os = "windows")]
    {
        // SAFETY: `this` is a live `SamplerView` called on the UI thread.
        let view = unsafe { &*from_view(this) };
        // SAFETY: `inner` is UI-thread-only per VST3 `IPlugView` contract.
        let inner = unsafe { &mut *view.inner.get() };
        if let Some(mut win) = inner.window.take() {
            win.destroy();
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = this;
    K_RESULT_OK
}

unsafe extern "system" fn view_on_wheel(_this: *mut c_void, _distance: f32) -> TResult {
    K_RESULT_FALSE
}

unsafe extern "system" fn view_on_key_down(
    _this: *mut c_void,
    _key: u16,
    _key_code: i16,
    _modifiers: i16,
) -> TResult {
    // Return K_RESULT_FALSE so DAW transport/shortcut keys stay responsive.
    K_RESULT_FALSE
}

unsafe extern "system" fn view_on_key_up(
    _this: *mut c_void,
    _key: u16,
    _key_code: i16,
    _modifiers: i16,
) -> TResult {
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
    #[cfg(target_os = "windows")]
    if let Some(ref mut win) = inner.window {
        win.resize(w, h);
    }
    K_RESULT_OK
}

unsafe extern "system" fn view_on_focus(_this: *mut c_void, _state: TBool) -> TResult {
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
