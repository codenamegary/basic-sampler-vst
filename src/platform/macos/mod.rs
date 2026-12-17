//! Zero-dependency macOS `NSView` child view host for `ViewSurface`.

mod ffi;
mod protocol;

use std::ffi::c_void;
use std::mem::{align_of, size_of};
use std::process::{Command, Stdio};
use std::ptr;
use std::sync::{Arc, OnceLock};

use ffi::{
    AutoreleasePool, BITMAP_INFO_BGRA_X, CGColorSpaceCreateDeviceRGB, CGColorSpaceRelease,
    CGContextDrawImage, CGContextRestoreGState, CGContextSaveGState, CGContextScaleCTM,
    CGContextSetInterpolationQuality, CGContextTranslateCTM, CGDataProviderCreateWithData,
    CGDataProviderRelease, CGImageCreate, CGImageRelease, CGRect, Class, ENCODING_BOOL_OBJ,
    ENCODING_BOOL_VOID, ENCODING_USIZE_OBJ, ENCODING_VOID_OBJ, ENCODING_VOID_RECT, Id, Imp,
    K_CG_INTERPOLATION_NONE, K_CG_RENDERING_INTENT_DEFAULT, NS_DRAG_OPERATION_COPY,
    NS_DRAG_OPERATION_NONE, NS_MODAL_RESPONSE_OK, NS_TRACKING_ACTIVE_ALWAYS,
    NS_TRACKING_CURSOR_UPDATE, NS_TRACKING_IN_VISIBLE_RECT, NS_TRACKING_MOUSE_ENTERED_AND_EXITED,
    NS_TRACKING_MOUSE_MOVED, NSPasteboardTypeFileURL, NSRunLoopCommonModes, OBJC_NO, OBJC_YES,
    ObjcBool, SURFACE_IVAR_NAME, Sel, TIMER_INTERVAL_SECS, VIEW_CLASS_NAME, class, class_addIvar,
    class_addMethod, class_getInstanceVariable, ivar_getOffset, msg_bool_id, msg_convert_point,
    msg_id, msg_id_id, msg_id_ptr_usize, msg_id_rect, msg_init_tracking_area, msg_isize, msg_point,
    msg_timer_with_interval, msg_u16, msg_usize, msg_void, msg_void_bool, msg_void_id,
    msg_void_id_id, msg_void_rect, ns_string, ns_string_to_rust, objc_allocateClassPair,
    objc_lookUpClass, objc_registerClassPair, object_getClass, sel,
};
use protocol::{
    checked_bitmap_layout, decode_modifiers, is_macos_platform_type, macos_cursor_selector,
    macos_key_to_slint_text, parse_file_url, point_to_view_xy,
};

use crate::bridge::SharedAudioBridge;
use crate::ui::{UiCursor, ViewSurface};

#[must_use]
pub(crate) fn is_platform_type_supported(platform_type: &[u8]) -> bool {
    is_macos_platform_type(platform_type)
}

/// Opens `url` in the default browser on the UI thread, ignoring failures silently.
pub(crate) fn open_url(url: &str) {
    // Failure is silent by design (no status pill).
    let _ = Command::new("open")
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

struct MacViewState {
    surface: ViewSurface,
    active_cursor: UiCursor,
}

pub(crate) struct NativeWindow {
    view: Id,
    timer: Id,
    tracking_area: Id,
    state_ptr: *mut MacViewState,
}

// SAFETY: `NativeWindow` is only accessed on the DAW UI thread per VST3 `IPlugView` contract.
unsafe impl Send for NativeWindow {}

impl NativeWindow {
    pub(crate) fn create(
        parent: *mut c_void,
        _frame: *mut c_void,
        width: i32,
        height: i32,
        bridge: Arc<SharedAudioBridge>,
    ) -> Option<Self> {
        if parent.is_null() {
            return None;
        }
        let _pool = AutoreleasePool::new();
        let w = width.max(1);
        let h = height.max(1);

        let view_cls = register_view_class();
        if view_cls.is_null() {
            return None;
        }

        let surface = ViewSurface::new(w, h, bridge)?;
        let state_ptr = Box::into_raw(Box::new(MacViewState {
            surface,
            active_cursor: UiCursor::Default,
        }));
        let frame = CGRect::new(0.0, 0.0, f64::from(w), f64::from(h));

        // SAFETY: `view_cls` is our registered `NSView` subclass; `alloc` + `initWithFrame:`
        // returns an owned (+1) `NSView` instance or null on failure.
        let view = unsafe {
            let alloc = msg_id(view_cls, sel(c"alloc"));
            if alloc.is_null() {
                ptr::null_mut()
            } else {
                msg_id_rect(alloc, sel(c"initWithFrame:"), frame)
            }
        };

        if view.is_null() {
            // SAFETY: View creation failed, so `state_ptr` is uniquely owned here.
            unsafe { drop(Box::from_raw(state_ptr)) };
            return None;
        }

        // SAFETY: `view` is a live `SamplerVst3View` instance and `state_ptr` remains valid
        // until cleared in `destroy`.
        unsafe { set_state_ptr(view, state_ptr) };

        // Register file URL drag-and-drop.
        let ns_array_cls = class(c"NSArray");
        if !ns_array_cls.is_null() {
            // SAFETY: `NSPasteboardTypeFileURL` is a valid AppKit `NSString` constant and
            // `NSArray +arrayWithObject:` / `NSView -registerForDraggedTypes:` accept it.
            unsafe {
                let file_url_type = NSPasteboardTypeFileURL;
                if !file_url_type.is_null() {
                    let types = msg_id_id(ns_array_cls, sel(c"arrayWithObject:"), file_url_type);
                    if !types.is_null() {
                        msg_void_id(view, sel(c"registerForDraggedTypes:"), types);
                    }
                }
            }
        }

        // Track hover events across the entire visible view area.
        let tracking_area = create_tracking_area(view, frame);
        if !tracking_area.is_null() {
            // SAFETY: `view` and `tracking_area` are valid AppKit objects.
            unsafe { msg_void_id(view, sel(c"addTrackingArea:"), tracking_area) };
        }

        // SAFETY: `parent` is a valid host `NSView` provided by the VST3 host in `IPlugView::attached`.
        unsafe { msg_void_id(parent, sel(c"addSubview:"), view) };

        // Schedule a repeating 40ms timer on `NSRunLoopCommonModes` for recording and modifier updates.
        let timer = create_and_schedule_timer(view);

        // SAFETY: `view` is a live `NSView`.
        unsafe { set_needs_display(view) };

        Some(Self {
            view,
            timer,
            tracking_area,
            state_ptr,
        })
    }

    pub(crate) fn resize(&mut self, width: i32, height: i32) {
        if self.view.is_null() || self.state_ptr.is_null() {
            return;
        }
        let _pool = AutoreleasePool::new();
        let w = width.max(1);
        let h = height.max(1);

        // SAFETY: `state_ptr` is owned by this `NativeWindow` on the UI thread.
        let state = unsafe { &mut *self.state_ptr };
        state.surface.resize(w, h);

        let frame = CGRect::new(0.0, 0.0, f64::from(w), f64::from(h));
        // SAFETY: `self.view` is a live `NSView` owned by this `NativeWindow`.
        unsafe {
            msg_void_rect(self.view, sel(c"setFrame:"), frame);
            set_needs_display(self.view);
        }
    }

    #[must_use]
    pub(crate) fn is_text_input_active(&self) -> bool {
        if self.view.is_null() || self.state_ptr.is_null() {
            return false;
        }
        // SAFETY: `state_ptr` is owned by this `NativeWindow` on the UI thread.
        unsafe { (*self.state_ptr).surface.is_text_input_active() }
    }

    pub(crate) fn on_key_pressed(&mut self, text: &str) -> bool {
        if self.view.is_null() || self.state_ptr.is_null() {
            return false;
        }
        let _pool = AutoreleasePool::new();
        // SAFETY: `state_ptr` is owned by this `NativeWindow` on the UI thread.
        let state = unsafe { &mut *self.state_ptr };
        let consumed = state.surface.on_key_pressed(text);
        if consumed {
            // SAFETY: `self.view` is a live `NSView`.
            unsafe {
                sync_first_responder(self.view, state.surface.is_text_input_active());
                set_needs_display(self.view);
            }
        }
        consumed
    }

    pub(crate) fn on_key_released(&mut self, text: &str) -> bool {
        if self.view.is_null() || self.state_ptr.is_null() {
            return false;
        }
        let _pool = AutoreleasePool::new();
        // SAFETY: `state_ptr` is owned by this `NativeWindow` on the UI thread.
        let state = unsafe { &mut *self.state_ptr };
        let consumed = state.surface.on_key_released(text);
        if consumed {
            // SAFETY: `self.view` is a live `NSView`.
            unsafe { set_needs_display(self.view) };
        }
        consumed
    }

    pub(crate) fn on_focus_lost(&mut self) {
        if self.view.is_null() || self.state_ptr.is_null() {
            return;
        }
        let _pool = AutoreleasePool::new();
        // SAFETY: `state_ptr` is owned by this `NativeWindow` on the UI thread.
        let state = unsafe { &mut *self.state_ptr };
        if state.surface.on_focus_lost() {
            // SAFETY: `self.view` is a live `NSView`.
            unsafe { set_needs_display(self.view) };
        }
    }

    pub(crate) fn destroy(&mut self) {
        let _pool = AutoreleasePool::new();

        if !self.timer.is_null() {
            // SAFETY: Invalidate before releasing to break `NSTimer`'s strong reference to `self.view`.
            unsafe {
                msg_void(self.timer, sel(c"invalidate"));
                msg_void(self.timer, sel(c"release"));
            }
            self.timer = ptr::null_mut();
        }

        if !self.tracking_area.is_null() {
            // SAFETY: Remove tracking area from `self.view` (if still live) before releasing it.
            unsafe {
                if !self.view.is_null() {
                    msg_void_id(self.view, sel(c"removeTrackingArea:"), self.tracking_area);
                }
                msg_void(self.tracking_area, sel(c"release"));
            }
            self.tracking_area = ptr::null_mut();
        }

        if !self.view.is_null() {
            // SAFETY: Clear `samplerSurface` ivar before removing `self.view` so no late AppKit
            // callback can dereference `self.state_ptr` during teardown.
            unsafe {
                set_state_ptr(self.view, ptr::null_mut());
                msg_void(self.view, sel(c"unregisterDraggedTypes"));
                msg_void(self.view, sel(c"removeFromSuperview"));
                msg_void(self.view, sel(c"release"));
            }
            self.view = ptr::null_mut();
        }

        if !self.state_ptr.is_null() {
            // SAFETY: `self.view` is detached with its ivar cleared and timer invalidated, so
            // `self.state_ptr` is uniquely owned here.
            unsafe { drop(Box::from_raw(self.state_ptr)) };
            self.state_ptr = ptr::null_mut();
        }
    }
}

impl Drop for NativeWindow {
    fn drop(&mut self) {
        self.destroy();
    }
}

fn register_view_class() -> Class {
    static VIEW_CLASS: OnceLock<usize> = OnceLock::new();
    let raw = *VIEW_CLASS.get_or_init(|| {
        // SAFETY: Registering an Objective-C subclass of `NSView` once per process is thread-safe
        // inside `OnceLock` and falls back to an existing class if already registered.
        let cls = unsafe {
            let existing = objc_lookUpClass(VIEW_CLASS_NAME.as_ptr());
            if !existing.is_null() {
                existing
            } else {
                let superclass = class(c"NSView");
                if superclass.is_null() {
                    return 0;
                }
                let allocated = objc_allocateClassPair(superclass, VIEW_CLASS_NAME.as_ptr(), 0);
                if allocated.is_null() {
                    return 0;
                }

                let ptr_size = size_of::<*mut c_void>();
                let ptr_align_log2 =
                    u8::try_from(align_of::<*mut c_void>().trailing_zeros()).unwrap_or(3);
                class_addIvar(
                    allocated,
                    SURFACE_IVAR_NAME.as_ptr(),
                    ptr_size,
                    ptr_align_log2,
                    c"^v".as_ptr(),
                );

                class_addMethod(
                    allocated,
                    sel(c"isFlipped"),
                    view_is_flipped as *const () as Imp,
                    ENCODING_BOOL_VOID.as_ptr(),
                );
                class_addMethod(
                    allocated,
                    sel(c"acceptsFirstMouse:"),
                    view_accepts_first_mouse as *const () as Imp,
                    ENCODING_BOOL_OBJ.as_ptr(),
                );
                class_addMethod(
                    allocated,
                    sel(c"acceptsFirstResponder"),
                    view_accepts_first_responder as *const () as Imp,
                    ENCODING_BOOL_VOID.as_ptr(),
                );
                class_addMethod(
                    allocated,
                    sel(c"resignFirstResponder"),
                    view_resign_first_responder as *const () as Imp,
                    ENCODING_BOOL_VOID.as_ptr(),
                );
                class_addMethod(
                    allocated,
                    sel(c"keyDown:"),
                    view_key_down as *const () as Imp,
                    ENCODING_VOID_OBJ.as_ptr(),
                );
                class_addMethod(
                    allocated,
                    sel(c"keyUp:"),
                    view_key_up as *const () as Imp,
                    ENCODING_VOID_OBJ.as_ptr(),
                );
                class_addMethod(
                    allocated,
                    sel(c"drawRect:"),
                    view_draw_rect as *const () as Imp,
                    ENCODING_VOID_RECT.as_ptr(),
                );
                class_addMethod(
                    allocated,
                    sel(c"mouseDown:"),
                    view_mouse_down as *const () as Imp,
                    ENCODING_VOID_OBJ.as_ptr(),
                );
                class_addMethod(
                    allocated,
                    sel(c"mouseDragged:"),
                    view_mouse_moved as *const () as Imp,
                    ENCODING_VOID_OBJ.as_ptr(),
                );
                class_addMethod(
                    allocated,
                    sel(c"mouseMoved:"),
                    view_mouse_moved as *const () as Imp,
                    ENCODING_VOID_OBJ.as_ptr(),
                );
                class_addMethod(
                    allocated,
                    sel(c"mouseUp:"),
                    view_mouse_up as *const () as Imp,
                    ENCODING_VOID_OBJ.as_ptr(),
                );
                class_addMethod(
                    allocated,
                    sel(c"mouseExited:"),
                    view_mouse_exited as *const () as Imp,
                    ENCODING_VOID_OBJ.as_ptr(),
                );
                class_addMethod(
                    allocated,
                    sel(c"cursorUpdate:"),
                    view_cursor_update as *const () as Imp,
                    ENCODING_VOID_OBJ.as_ptr(),
                );
                class_addMethod(
                    allocated,
                    sel(c"flagsChanged:"),
                    view_flags_changed as *const () as Imp,
                    ENCODING_VOID_OBJ.as_ptr(),
                );
                class_addMethod(
                    allocated,
                    sel(c"onTimer:"),
                    view_on_timer as *const () as Imp,
                    ENCODING_VOID_OBJ.as_ptr(),
                );
                class_addMethod(
                    allocated,
                    sel(c"draggingEntered:"),
                    view_dragging_entered as *const () as Imp,
                    ENCODING_USIZE_OBJ.as_ptr(),
                );
                class_addMethod(
                    allocated,
                    sel(c"performDragOperation:"),
                    view_perform_drag_operation as *const () as Imp,
                    ENCODING_BOOL_OBJ.as_ptr(),
                );

                objc_registerClassPair(allocated);
                allocated
            }
        };
        cls as usize
    });
    raw as Class
}

fn create_tracking_area(view: Id, frame: CGRect) -> Id {
    let cls = class(c"NSTrackingArea");
    if cls.is_null() {
        return ptr::null_mut();
    }
    let options = NS_TRACKING_MOUSE_ENTERED_AND_EXITED
        | NS_TRACKING_MOUSE_MOVED
        | NS_TRACKING_CURSOR_UPDATE
        | NS_TRACKING_ACTIVE_ALWAYS
        | NS_TRACKING_IN_VISIBLE_RECT;
    // SAFETY: `NSTrackingArea` implements `alloc` and `initWithRect:options:owner:userInfo:`.
    unsafe {
        let alloc = msg_id(cls, sel(c"alloc"));
        if alloc.is_null() {
            return ptr::null_mut();
        }
        msg_init_tracking_area(
            alloc,
            sel(c"initWithRect:options:owner:userInfo:"),
            frame,
            options,
            view,
            ptr::null_mut(),
        )
    }
}

fn create_and_schedule_timer(view: Id) -> Id {
    let timer_cls = class(c"NSTimer");
    let run_loop_cls = class(c"NSRunLoop");
    if timer_cls.is_null() || run_loop_cls.is_null() {
        return ptr::null_mut();
    }
    // SAFETY: Creates a repeating `NSTimer` targeting `view` with `onTimer:`, retains it for
    // `NativeWindow` ownership, and schedules it on the main run loop in common modes.
    unsafe {
        let timer = msg_timer_with_interval(
            timer_cls,
            sel(c"timerWithTimeInterval:target:selector:userInfo:repeats:"),
            TIMER_INTERVAL_SECS,
            view,
            sel(c"onTimer:"),
            ptr::null_mut(),
            OBJC_YES,
        );
        if timer.is_null() {
            return ptr::null_mut();
        }
        let timer = msg_id(timer, sel(c"retain"));
        let run_loop = msg_id(run_loop_cls, sel(c"mainRunLoop"));
        if !run_loop.is_null() {
            msg_void_id_id(
                run_loop,
                sel(c"addTimer:forMode:"),
                timer,
                NSRunLoopCommonModes,
            );
        }
        timer
    }
}

/// # Safety
/// `view` must be a live instance of `SamplerVst3View`.
unsafe fn state_ivar_slot(view: Id) -> Option<*mut *mut MacViewState> {
    if view.is_null() {
        return None;
    }
    // SAFETY: `view` is a live `SamplerVst3View` whose class declares `SURFACE_IVAR_NAME`.
    unsafe {
        let cls = object_getClass(view);
        if cls.is_null() {
            return None;
        }
        let ivar = class_getInstanceVariable(cls, SURFACE_IVAR_NAME.as_ptr());
        if ivar.is_null() {
            return None;
        }
        let offset = ivar_getOffset(ivar);
        Some(view.cast::<u8>().offset(offset).cast::<*mut MacViewState>())
    }
}

/// # Safety
/// `view` must be a live instance of `SamplerVst3View`.
unsafe fn set_state_ptr(view: Id, state_ptr: *mut MacViewState) {
    // SAFETY: Caller guarantees `view` is a live `SamplerVst3View`.
    if let Some(slot) = unsafe { state_ivar_slot(view) } {
        // SAFETY: `slot` points to the aligned pointer-sized `samplerSurface` ivar inside `view`.
        unsafe { *slot = state_ptr };
    }
}

/// # Safety
/// `view` must be a live instance of `SamplerVst3View` accessed on the UI thread.
unsafe fn get_state<'a>(view: Id) -> Option<&'a mut MacViewState> {
    // SAFETY: Caller guarantees `view` is a live `SamplerVst3View` on the UI thread.
    let slot = unsafe { state_ivar_slot(view) }?;
    // SAFETY: `slot` stores either null or a live `*mut MacViewState` owned by `NativeWindow`.
    let ptr = unsafe { *slot };
    if ptr.is_null() {
        None
    } else {
        // SAFETY: Non-null `ptr` is valid on the UI thread until cleared in `NativeWindow::destroy`.
        Some(unsafe { &mut *ptr })
    }
}

/// # Safety
/// `view` must be a live instance of `SamplerVst3View` accessed on the UI thread.
unsafe fn get_surface<'a>(view: Id) -> Option<&'a mut ViewSurface> {
    // SAFETY: Caller guarantees `view` is a live `SamplerVst3View` on the UI thread.
    unsafe { get_state(view) }.map(|state| &mut state.surface)
}

fn apply_nscursor(cursor: UiCursor) {
    let cursor_cls = class(c"NSCursor");
    if cursor_cls.is_null() {
        return;
    }
    let selector = sel(macos_cursor_selector(cursor));
    // SAFETY: Every selector from `macos_cursor_selector` is a standard `NSCursor` class method
    // returning an `NSCursor*` that implements `-set`.
    unsafe {
        let obj = msg_id(cursor_cls, selector);
        if !obj.is_null() {
            msg_void(obj, sel(c"set"));
        }
    }
}

fn sync_cursor(state: &mut MacViewState, force: bool) {
    let next = state.surface.cursor();
    if force || next != state.active_cursor {
        state.active_cursor = next;
        apply_nscursor(next);
    }
}

/// # Safety
/// `view` must be a live `NSView`.
#[inline]
unsafe fn set_needs_display(view: Id) {
    // SAFETY: Caller guarantees `view` is a live `NSView`.
    unsafe { msg_void_bool(view, sel(c"setNeedsDisplay:"), OBJC_YES) };
}

/// # Safety
/// `view` must be a live `NSView` and `event` must be a live `NSEvent`.
unsafe fn event_view_xy(view: Id, event: Id) -> (i32, i32) {
    if event.is_null() {
        return (0, 0);
    }
    // SAFETY: `event` is an `NSEvent` and `view` is an `NSView`.
    let local = unsafe {
        let win_pt = msg_point(event, sel(c"locationInWindow"));
        msg_convert_point(
            view,
            sel(c"convertPoint:fromView:"),
            win_pt,
            ptr::null_mut(),
        )
    };
    point_to_view_xy(local.x, local.y)
}

/// # Safety
/// `event` must be null or a live `NSEvent`.
unsafe fn event_modifiers(event: Id) -> (bool, bool) {
    if event.is_null() {
        return (false, false);
    }
    // SAFETY: `event` is a valid `NSEvent` implementing `-modifierFlags`.
    let flags = unsafe { msg_usize(event, sel(c"modifierFlags")) };
    decode_modifiers(flags)
}

fn current_ctrl_modifier() -> bool {
    let cls = class(c"NSEvent");
    if cls.is_null() {
        return false;
    }
    // SAFETY: `NSEvent` implements class method `+modifierFlags` returning `NSEventModifierFlags`.
    let flags = unsafe { msg_usize(cls, sel(c"modifierFlags")) };
    decode_modifiers(flags).0
}

fn open_wav_file_dialog() -> Option<String> {
    let panel_cls = class(c"NSOpenPanel");
    if panel_cls.is_null() {
        return None;
    }
    // SAFETY: Standard AppKit modal `NSOpenPanel` lifecycle inside an autorelease pool.
    unsafe {
        let panel = msg_id(panel_cls, sel(c"openPanel"));
        if panel.is_null() {
            return None;
        }
        msg_void_bool(panel, sel(c"setCanChooseFiles:"), OBJC_YES);
        msg_void_bool(panel, sel(c"setCanChooseDirectories:"), OBJC_NO);
        msg_void_bool(panel, sel(c"setAllowsMultipleSelection:"), OBJC_NO);

        let title = ns_string(c"Load WAV Sample");
        if !title.is_null() {
            msg_void_id(panel, sel(c"setTitle:"), title);
        }

        let array_cls = class(c"NSArray");
        let wav_lower = ns_string(c"wav");
        let wav_upper = ns_string(c"WAV");
        if !array_cls.is_null() && !wav_lower.is_null() && !wav_upper.is_null() {
            let items = [wav_lower, wav_upper];
            let allowed = msg_id_ptr_usize(
                array_cls,
                sel(c"arrayWithObjects:count:"),
                items.as_ptr(),
                items.len(),
            );
            if !allowed.is_null() {
                msg_void_id(panel, sel(c"setAllowedFileTypes:"), allowed);
            }
        }

        let response = msg_isize(panel, sel(c"runModal"));
        if response != NS_MODAL_RESPONSE_OK {
            return None;
        }

        let url = msg_id(panel, sel(c"URL"));
        if url.is_null() {
            return None;
        }
        let path = msg_id(url, sel(c"path"));
        ns_string_to_rust(path)
    }
}

/// # Safety
/// `sender` must be null or a live `id<NSDraggingInfo>`.
unsafe fn extract_dropped_file_path(sender: Id) -> Option<String> {
    if sender.is_null() {
        return None;
    }
    // SAFETY: `sender` conforms to `NSDraggingInfo` and `NSPasteboardTypeFileURL` is an AppKit constant.
    unsafe {
        let pasteboard = msg_id(sender, sel(c"draggingPasteboard"));
        if pasteboard.is_null() {
            return None;
        }
        let file_url_type = NSPasteboardTypeFileURL;
        if file_url_type.is_null() {
            return None;
        }
        let raw_url = msg_id_id(pasteboard, sel(c"stringForType:"), file_url_type);
        if raw_url.is_null() {
            return None;
        }

        // Resolve Finder `file:///.file/id=...` reference URLs via `NSURL -filePathURL`.
        let nsurl_cls = class(c"NSURL");
        if !nsurl_cls.is_null() {
            let url = msg_id_id(nsurl_cls, sel(c"URLWithString:"), raw_url);
            if !url.is_null() {
                let resolved = msg_id(url, sel(c"filePathURL"));
                let target = if resolved.is_null() { url } else { resolved };
                let path = msg_id(target, sel(c"path"));
                if let Some(decoded) = ns_string_to_rust(path)
                    && !decoded.is_empty()
                {
                    return Some(decoded);
                }
            }
        }

        let fallback = ns_string_to_rust(raw_url)?;
        parse_file_url(&fallback)
    }
}

unsafe extern "C" fn release_owned_pixels(info: *mut c_void, _data: *const c_void, _size: usize) {
    if !info.is_null() {
        // SAFETY: `info` was created via `Box::into_raw(Box::new(Box::<[u32]>::...))` in `view_draw_rect`.
        unsafe { drop(Box::from_raw(info.cast::<Box<[u32]>>())) };
    }
}

extern "C" fn view_is_flipped(_self_id: Id, _cmd: Sel) -> ObjcBool {
    OBJC_YES
}

extern "C" fn view_accepts_first_mouse(_self_id: Id, _cmd: Sel, _event: Id) -> ObjcBool {
    OBJC_YES
}

unsafe extern "C" fn view_draw_rect(self_id: Id, _cmd: Sel, _dirty_rect: CGRect) {
    let _pool = AutoreleasePool::new();
    // SAFETY: `self_id` is a live `SamplerVst3View` invoked by AppKit on the main thread.
    let Some(surface) = (unsafe { get_surface(self_id) }) else {
        return;
    };

    let (pixels, w, h) = surface.present_pixels();
    let Some((width, height, bytes_per_row)) = checked_bitmap_layout(w, h) else {
        return;
    };
    let Some(pixel_count) = width.checked_mul(height) else {
        return;
    };
    if pixels.len() < pixel_count {
        return;
    }

    let gfx_cls = class(c"NSGraphicsContext");
    if gfx_cls.is_null() {
        return;
    }

    // SAFETY: Inside `drawRect:`, `[[NSGraphicsContext currentContext] CGContext]` returns the
    // active CoreGraphics drawing context for this view.
    let cg_ctx = unsafe {
        let current = msg_id(gfx_cls, sel(c"currentContext"));
        if current.is_null() {
            return;
        }
        msg_id(current, sel(c"CGContext"))
    };
    if cg_ctx.is_null() {
        return;
    }

    // SAFETY: Creates a device RGB color space, owns a copy of the framebuffer pixels until
    // CoreGraphics releases the data provider, blits right-side-up into the flipped view context,
    // and releases all CoreGraphics objects.
    unsafe {
        let color_space = CGColorSpaceCreateDeviceRGB();
        if color_space.is_null() {
            return;
        }

        let owned: Box<Box<[u32]>> = Box::new(pixels[..pixel_count].to_vec().into_boxed_slice());
        let data_ptr = owned.as_ptr().cast::<c_void>();
        let byte_len = bytes_per_row * height;
        let info_ptr = Box::into_raw(owned).cast::<c_void>();

        let provider =
            CGDataProviderCreateWithData(info_ptr, data_ptr, byte_len, Some(release_owned_pixels));
        if provider.is_null() {
            drop(Box::from_raw(info_ptr.cast::<Box<[u32]>>()));
            CGColorSpaceRelease(color_space);
            return;
        }

        let image = CGImageCreate(
            width,
            height,
            8,
            32,
            bytes_per_row,
            color_space,
            BITMAP_INFO_BGRA_X,
            provider,
            ptr::null(),
            false,
            K_CG_RENDERING_INTENT_DEFAULT,
        );

        if !image.is_null() {
            CGContextSaveGState(cg_ctx);
            CGContextTranslateCTM(cg_ctx, 0.0, height as f64);
            CGContextScaleCTM(cg_ctx, 1.0, -1.0);
            CGContextSetInterpolationQuality(cg_ctx, K_CG_INTERPOLATION_NONE);
            CGContextDrawImage(
                cg_ctx,
                CGRect::new(0.0, 0.0, width as f64, height as f64),
                image,
            );
            CGContextRestoreGState(cg_ctx);
            CGImageRelease(image);
        }

        CGDataProviderRelease(provider);
        CGColorSpaceRelease(color_space);
    }
}

unsafe extern "C" fn view_mouse_down(self_id: Id, _cmd: Sel, event: Id) {
    let _pool = AutoreleasePool::new();
    // SAFETY: `self_id` is a live `SamplerVst3View` and `event` is an AppKit `NSEvent`.
    let Some(state) = (unsafe { get_state(self_id) }) else {
        return;
    };
    // SAFETY: `self_id` and `event` are valid AppKit objects on the UI thread.
    let (x, y) = unsafe { event_view_xy(self_id, event) };
    // SAFETY: `event` is a valid `NSEvent`.
    let (ctrl, shift) = unsafe { event_modifiers(event) };

    let result = state.surface.on_mouse_down(x, y, ctrl, shift);
    sync_cursor(state, false);
    if result.open_file_dialog {
        if let Some(path) = open_wav_file_dialog()
            && state.surface.load_file_into_selected_pad(&path)
        {
            // SAFETY: `self_id` is a live `NSView`.
            unsafe { set_needs_display(self_id) };
        }
    } else if result.dirty {
        // SAFETY: `self_id` is a live `NSView`.
        unsafe { set_needs_display(self_id) };
    }
}

unsafe extern "C" fn view_mouse_moved(self_id: Id, _cmd: Sel, event: Id) {
    let _pool = AutoreleasePool::new();
    // SAFETY: `self_id` is a live `SamplerVst3View` on the UI thread.
    let Some(state) = (unsafe { get_state(self_id) }) else {
        return;
    };
    // SAFETY: `self_id` and `event` are valid AppKit objects.
    let (x, y) = unsafe { event_view_xy(self_id, event) };
    // SAFETY: `event` is a valid `NSEvent`.
    let (ctrl, _) = unsafe { event_modifiers(event) };

    let dirty = state.surface.on_mouse_move(x, y, ctrl);
    sync_cursor(state, false);
    if dirty {
        // SAFETY: `self_id` is a live `NSView`.
        unsafe { set_needs_display(self_id) };
    }
}

unsafe extern "C" fn view_mouse_up(self_id: Id, _cmd: Sel, _event: Id) {
    let _pool = AutoreleasePool::new();
    // SAFETY: `self_id` is a live `SamplerVst3View` on the UI thread.
    let Some(state) = (unsafe { get_state(self_id) }) else {
        return;
    };
    let dirty = state.surface.on_mouse_up();
    sync_cursor(state, false);
    if let Some(url) = state.surface.take_pending_url() {
        open_url(url);
    }
    // SAFETY: `self_id` is a live `NSView`; sync first responder with inline text editing.
    unsafe { sync_first_responder(self_id, state.surface.is_text_input_active()) };
    if dirty {
        // SAFETY: `self_id` is a live `NSView`.
        unsafe { set_needs_display(self_id) };
    }
}

unsafe extern "C" fn view_mouse_exited(self_id: Id, _cmd: Sel, _event: Id) {
    let _pool = AutoreleasePool::new();
    // SAFETY: `self_id` is a live `SamplerVst3View` on the UI thread.
    let Some(state) = (unsafe { get_state(self_id) }) else {
        return;
    };
    let dirty = state.surface.on_mouse_leave();
    sync_cursor(state, true);
    if dirty {
        // SAFETY: `self_id` is a live `NSView`.
        unsafe { set_needs_display(self_id) };
    }
}

unsafe extern "C" fn view_cursor_update(self_id: Id, _cmd: Sel, _event: Id) {
    let _pool = AutoreleasePool::new();
    // SAFETY: `self_id` is a live `SamplerVst3View` on the UI thread.
    let Some(state) = (unsafe { get_state(self_id) }) else {
        return;
    };
    sync_cursor(state, true);
}

/// # Safety
/// `view` must be a live `NSView`.
unsafe fn sync_first_responder(view: Id, active: bool) {
    // SAFETY: `NSView -window` returns null or the owning `NSWindow`.
    let window = unsafe { msg_id(view, sel(c"window")) };
    if window.is_null() {
        return;
    }
    if active {
        // SAFETY: `window` is a live `NSWindow` and `view` is a live `NSView`.
        let _ = unsafe { msg_bool_id(window, sel(c"makeFirstResponder:"), view) };
    } else {
        // SAFETY: `NSWindow -firstResponder` returns the current responder.
        let current = unsafe { msg_id(window, sel(c"firstResponder")) };
        if current == view {
            // SAFETY: Release first responder back to the host window when editing ends.
            let _ = unsafe { msg_bool_id(window, sel(c"makeFirstResponder:"), ptr::null_mut()) };
        }
    }
}

unsafe extern "C" fn view_accepts_first_responder(self_id: Id, _cmd: Sel) -> ObjcBool {
    // SAFETY: `self_id` is a live `SamplerVst3View` on the UI thread.
    let Some(surface) = (unsafe { get_surface(self_id) }) else {
        return OBJC_NO;
    };
    if surface.is_text_input_active() {
        OBJC_YES
    } else {
        OBJC_NO
    }
}

unsafe extern "C" fn view_resign_first_responder(self_id: Id, _cmd: Sel) -> ObjcBool {
    let _pool = AutoreleasePool::new();
    // SAFETY: `self_id` is a live `SamplerVst3View` on the UI thread.
    if let Some(surface) = (unsafe { get_surface(self_id) })
        && surface.on_focus_lost()
    {
        // SAFETY: `self_id` is a live `NSView`.
        unsafe { set_needs_display(self_id) };
    }
    OBJC_YES
}

unsafe extern "C" fn view_key_down(self_id: Id, _cmd: Sel, event: Id) {
    let _pool = AutoreleasePool::new();
    // SAFETY: `self_id` is a live `SamplerVst3View` on the UI thread.
    let Some(surface) = (unsafe { get_surface(self_id) }) else {
        return;
    };
    if !surface.is_text_input_active() {
        return;
    }
    // SAFETY: `event` is a valid AppKit key `NSEvent`.
    let key_code = unsafe { msg_u16(event, sel(c"keyCode")) };
    // SAFETY: `event` is a valid AppKit key `NSEvent` returning an autoreleased `NSString`.
    let chars_obj = unsafe { msg_id(event, sel(c"characters")) };
    // SAFETY: `chars_obj` is null or a valid `NSString`.
    let chars = unsafe { ns_string_to_rust(chars_obj) }.unwrap_or_default();
    if let Some(text) = macos_key_to_slint_text(key_code, &chars)
        && surface.on_key_pressed(&text)
    {
        // SAFETY: `self_id` is a live `NSView`.
        unsafe {
            sync_first_responder(self_id, surface.is_text_input_active());
            set_needs_display(self_id);
        }
    }
}

unsafe extern "C" fn view_key_up(self_id: Id, _cmd: Sel, event: Id) {
    let _pool = AutoreleasePool::new();
    // SAFETY: `self_id` is a live `SamplerVst3View` on the UI thread.
    let Some(surface) = (unsafe { get_surface(self_id) }) else {
        return;
    };
    // SAFETY: `event` is a valid AppKit key `NSEvent`.
    let key_code = unsafe { msg_u16(event, sel(c"keyCode")) };
    // SAFETY: `event` is a valid AppKit key `NSEvent` returning an autoreleased `NSString`.
    let chars_obj = unsafe { msg_id(event, sel(c"characters")) };
    // SAFETY: `chars_obj` is null or a valid `NSString`.
    let chars = unsafe { ns_string_to_rust(chars_obj) }.unwrap_or_default();
    if let Some(text) = macos_key_to_slint_text(key_code, &chars)
        && surface.on_key_released(&text)
    {
        // SAFETY: `self_id` is a live `NSView`.
        unsafe { set_needs_display(self_id) };
    }
}

unsafe extern "C" fn view_flags_changed(self_id: Id, _cmd: Sel, event: Id) {
    let _pool = AutoreleasePool::new();
    // SAFETY: `self_id` is a live `SamplerVst3View` on the UI thread.
    let Some(surface) = (unsafe { get_surface(self_id) }) else {
        return;
    };
    // SAFETY: `event` is a valid `NSEvent`.
    let (ctrl, _) = unsafe { event_modifiers(event) };
    if surface.on_timer(ctrl) {
        // SAFETY: `self_id` is a live `NSView`.
        unsafe { set_needs_display(self_id) };
    }
}

unsafe extern "C" fn view_on_timer(self_id: Id, _cmd: Sel, _timer: Id) {
    let _pool = AutoreleasePool::new();
    // SAFETY: `self_id` is a live `SamplerVst3View` on the UI thread.
    let Some(surface) = (unsafe { get_surface(self_id) }) else {
        return;
    };
    if surface.on_timer(current_ctrl_modifier()) {
        // SAFETY: `self_id` is a live `NSView`.
        unsafe { set_needs_display(self_id) };
    }
}

unsafe extern "C" fn view_dragging_entered(_self_id: Id, _cmd: Sel, sender: Id) -> usize {
    let _pool = AutoreleasePool::new();
    // SAFETY: `sender` conforms to `NSDraggingInfo`.
    if unsafe { extract_dropped_file_path(sender) }.is_some() {
        NS_DRAG_OPERATION_COPY
    } else {
        NS_DRAG_OPERATION_NONE
    }
}

unsafe extern "C" fn view_perform_drag_operation(self_id: Id, _cmd: Sel, sender: Id) -> ObjcBool {
    let _pool = AutoreleasePool::new();
    // SAFETY: `self_id` is a live `SamplerVst3View` on the UI thread.
    let Some(surface) = (unsafe { get_surface(self_id) }) else {
        return OBJC_NO;
    };
    // SAFETY: `sender` conforms to `NSDraggingInfo`.
    let Some(path) = (unsafe { extract_dropped_file_path(sender) }) else {
        return OBJC_NO;
    };
    // SAFETY: `sender` implements `-draggingLocation` and `self_id` is an `NSView`.
    let local = unsafe {
        let win_pt = msg_point(sender, sel(c"draggingLocation"));
        msg_convert_point(
            self_id,
            sel(c"convertPoint:fromView:"),
            win_pt,
            ptr::null_mut(),
        )
    };
    let (x, y) = point_to_view_xy(local.x, local.y);
    if surface.on_file_dropped(x, y, &path) {
        // SAFETY: `self_id` is a live `NSView`.
        unsafe { set_needs_display(self_id) };
        OBJC_YES
    } else {
        OBJC_NO
    }
}
