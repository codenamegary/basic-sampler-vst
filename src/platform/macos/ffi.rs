//! Raw 64-bit macOS Objective-C, AppKit, Foundation, and CoreGraphics FFI declarations.

use std::ffi::{CStr, c_char, c_void};
use std::mem::{align_of, size_of, transmute};
use std::ptr;

pub(super) type Id = *mut c_void;
pub(super) type Class = *mut c_void;
pub(super) type Sel = *mut c_void;
pub(super) type Ivar = *mut c_void;
pub(super) type Imp = *const c_void;

pub(super) type CGColorSpaceRef = *mut c_void;
pub(super) type CGDataProviderRef = *mut c_void;
pub(super) type CGImageRef = *mut c_void;
pub(super) type CGContextRef = *mut c_void;

cfg_select! {
    target_arch = "aarch64" => {
        pub(super) type ObjcBool = bool;
        pub(super) const OBJC_YES: ObjcBool = true;
        pub(super) const OBJC_NO: ObjcBool = false;
        pub(super) const ENCODING_BOOL_VOID: &CStr = c"B@:";
        pub(super) const ENCODING_BOOL_OBJ: &CStr = c"B@:@";
    }
    _ => {
        pub(super) type ObjcBool = i8;
        pub(super) const OBJC_YES: ObjcBool = 1;
        pub(super) const OBJC_NO: ObjcBool = 0;
        pub(super) const ENCODING_BOOL_VOID: &CStr = c"c@:";
        pub(super) const ENCODING_BOOL_OBJ: &CStr = c"c@:@";
    }
}

pub(super) const ENCODING_VOID_OBJ: &CStr = c"v@:@";
pub(super) const ENCODING_VOID_RECT: &CStr = c"v@:{CGRect={CGPoint=dd}{CGSize=dd}}";
pub(super) const ENCODING_USIZE_OBJ: &CStr = c"Q@:@";

pub(super) const TIMER_INTERVAL_SECS: f64 = 0.04;

pub(super) const NS_TRACKING_MOUSE_ENTERED_AND_EXITED: usize = 0x01;
pub(super) const NS_TRACKING_MOUSE_MOVED: usize = 0x02;
pub(super) const NS_TRACKING_CURSOR_UPDATE: usize = 0x04;
pub(super) const NS_TRACKING_ACTIVE_ALWAYS: usize = 0x80;
pub(super) const NS_TRACKING_IN_VISIBLE_RECT: usize = 0x200;

pub(super) const NS_DRAG_OPERATION_NONE: usize = 0;
pub(super) const NS_DRAG_OPERATION_COPY: usize = 1;
pub(super) const NS_MODAL_RESPONSE_OK: isize = 1;

// CoreGraphics: 32-bit little-endian 0xXXRRGGBB ([B, G, R, X] in memory).
pub(super) const K_CG_IMAGE_ALPHA_NONE_SKIP_FIRST: u32 = 6;
pub(super) const K_CG_BITMAP_BYTE_ORDER_32_LITTLE: u32 = 2 << 12;
pub(super) const BITMAP_INFO_BGRA_X: u32 =
    K_CG_IMAGE_ALPHA_NONE_SKIP_FIRST | K_CG_BITMAP_BYTE_ORDER_32_LITTLE;
pub(super) const K_CG_RENDERING_INTENT_DEFAULT: i32 = 0;
pub(super) const K_CG_INTERPOLATION_NONE: i32 = 1;

pub(super) const VIEW_CLASS_NAME: &CStr = c"SamplerVst3View";
pub(super) const SURFACE_IVAR_NAME: &CStr = c"samplerSurface";

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct CGPoint {
    pub(super) x: f64,
    pub(super) y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct CGSize {
    pub(super) width: f64,
    pub(super) height: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct CGRect {
    pub(super) origin: CGPoint,
    pub(super) size: CGSize,
}

impl CGRect {
    #[must_use]
    pub(super) const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            origin: CGPoint { x, y },
            size: CGSize { width, height },
        }
    }
}

// Compile-time ABI layout checks for 64-bit macOS CoreGraphics structs.
const _: () = {
    assert!(size_of::<CGPoint>() == 16);
    assert!(align_of::<CGPoint>() == 8);
    assert!(size_of::<CGSize>() == 16);
    assert!(align_of::<CGSize>() == 8);
    assert!(size_of::<CGRect>() == 32);
    assert!(align_of::<CGRect>() == 8);
};

#[link(name = "objc")]
unsafe extern "C" {
    pub(super) fn objc_getClass(name: *const c_char) -> Class;
    pub(super) fn objc_lookUpClass(name: *const c_char) -> Class;
    pub(super) fn objc_allocateClassPair(
        superclass: Class,
        name: *const c_char,
        extra_bytes: usize,
    ) -> Class;
    pub(super) fn objc_registerClassPair(cls: Class);
    pub(super) fn class_addMethod(
        cls: Class,
        name: Sel,
        imp: Imp,
        types: *const c_char,
    ) -> ObjcBool;
    pub(super) fn class_addIvar(
        cls: Class,
        name: *const c_char,
        size: usize,
        alignment: u8,
        types: *const c_char,
    ) -> ObjcBool;
    pub(super) fn class_getInstanceVariable(cls: Class, name: *const c_char) -> Ivar;
    pub(super) fn ivar_getOffset(ivar: Ivar) -> isize;
    pub(super) fn object_getClass(obj: Id) -> Class;
    pub(super) fn sel_registerName(name: *const c_char) -> Sel;
    pub(super) fn objc_autoreleasePoolPush() -> *mut c_void;
    pub(super) fn objc_autoreleasePoolPop(pool: *mut c_void);
    fn objc_msgSend();
}

#[link(name = "Foundation", kind = "framework")]
unsafe extern "C" {
    pub(super) static NSRunLoopCommonModes: Id;
}

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {
    pub(super) static NSPasteboardTypeFileURL: Id;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    pub(super) fn CGColorSpaceCreateDeviceRGB() -> CGColorSpaceRef;
    pub(super) fn CGColorSpaceRelease(space: CGColorSpaceRef);
    pub(super) fn CGDataProviderCreateWithData(
        info: *mut c_void,
        data: *const c_void,
        size: usize,
        release_data: Option<unsafe extern "C" fn(*mut c_void, *const c_void, usize)>,
    ) -> CGDataProviderRef;
    pub(super) fn CGDataProviderRelease(provider: CGDataProviderRef);
    pub(super) fn CGImageCreate(
        width: usize,
        height: usize,
        bits_per_component: usize,
        bits_per_pixel: usize,
        bytes_per_row: usize,
        space: CGColorSpaceRef,
        bitmap_info: u32,
        provider: CGDataProviderRef,
        decode: *const f64,
        should_interpolate: bool,
        intent: i32,
    ) -> CGImageRef;
    pub(super) fn CGImageRelease(image: CGImageRef);
    pub(super) fn CGContextSaveGState(c: CGContextRef);
    pub(super) fn CGContextRestoreGState(c: CGContextRef);
    pub(super) fn CGContextTranslateCTM(c: CGContextRef, tx: f64, ty: f64);
    pub(super) fn CGContextScaleCTM(c: CGContextRef, sx: f64, sy: f64);
    pub(super) fn CGContextSetInterpolationQuality(c: CGContextRef, quality: i32);
    pub(super) fn CGContextDrawImage(c: CGContextRef, rect: CGRect, image: CGImageRef);
}

/// RAII Objective-C autorelease pool guard for FFI entry points and callbacks.
pub(super) struct AutoreleasePool {
    token: *mut c_void,
}

impl AutoreleasePool {
    pub(super) fn new() -> Self {
        // SAFETY: `objc_autoreleasePoolPush` is safe on any thread with libobjc loaded.
        let token = unsafe { objc_autoreleasePoolPush() };
        Self { token }
    }
}

impl Drop for AutoreleasePool {
    fn drop(&mut self) {
        if !self.token.is_null() {
            // SAFETY: Matches `objc_autoreleasePoolPush` in `Self::new`.
            unsafe { objc_autoreleasePoolPop(self.token) };
            self.token = ptr::null_mut();
        }
    }
}

#[inline]
pub(super) fn sel(name: &CStr) -> Sel {
    // SAFETY: `name` is a valid null-terminated ASCII selector name.
    unsafe { sel_registerName(name.as_ptr()) }
}

#[inline]
pub(super) fn class(name: &CStr) -> Class {
    // SAFETY: `name` is a valid null-terminated ASCII class name.
    unsafe { objc_getClass(name.as_ptr()) }
}

/// # Safety
/// `obj` must be null or a valid Objective-C object/class implementing `selector` as `() -> ()`.
#[inline]
pub(super) unsafe fn msg_void(obj: Id, selector: Sel) {
    // SAFETY: Casting `objc_msgSend` to the exact non-variadic signature matches the ABI on
    // both `aarch64` and `x86_64`.
    let f: unsafe extern "C" fn(Id, Sel) = unsafe { transmute(objc_msgSend as *const ()) };
    // SAFETY: Caller guarantees receiver and selector signature match.
    unsafe { f(obj, selector) };
}

/// # Safety
/// `obj` must be null or a valid Objective-C object/class implementing `selector` as `() -> Id`.
#[inline]
pub(super) unsafe fn msg_id(obj: Id, selector: Sel) -> Id {
    // SAFETY: Exact non-variadic signature cast for `objc_msgSend`.
    let f: unsafe extern "C" fn(Id, Sel) -> Id = unsafe { transmute(objc_msgSend as *const ()) };
    // SAFETY: Caller guarantees receiver and selector signature match.
    unsafe { f(obj, selector) }
}

/// # Safety
/// `obj` must be null or a valid Objective-C object/class implementing `selector` as `(Id) -> ()`.
#[inline]
pub(super) unsafe fn msg_void_id(obj: Id, selector: Sel, arg: Id) {
    // SAFETY: Exact non-variadic signature cast for `objc_msgSend`.
    let f: unsafe extern "C" fn(Id, Sel, Id) = unsafe { transmute(objc_msgSend as *const ()) };
    // SAFETY: Caller guarantees receiver and selector signature match.
    unsafe { f(obj, selector, arg) };
}

/// # Safety
/// `obj` must be null or a valid Objective-C object/class implementing `selector` as `(ObjcBool) -> ()`.
#[inline]
pub(super) unsafe fn msg_void_bool(obj: Id, selector: Sel, arg: ObjcBool) {
    // SAFETY: Exact non-variadic signature cast for `objc_msgSend`.
    let f: unsafe extern "C" fn(Id, Sel, ObjcBool) =
        unsafe { transmute(objc_msgSend as *const ()) };
    // SAFETY: Caller guarantees receiver and selector signature match.
    unsafe { f(obj, selector, arg) };
}

/// # Safety
/// `obj` must be null or a valid Objective-C object/class implementing `selector` as `(CGRect) -> ()`.
#[inline]
pub(super) unsafe fn msg_void_rect(obj: Id, selector: Sel, rect: CGRect) {
    // SAFETY: Exact non-variadic signature cast for `objc_msgSend`.
    let f: unsafe extern "C" fn(Id, Sel, CGRect) = unsafe { transmute(objc_msgSend as *const ()) };
    // SAFETY: Caller guarantees receiver and selector signature match.
    unsafe { f(obj, selector, rect) };
}

/// # Safety
/// `obj` must be null or a valid Objective-C object/class implementing `selector` as `(Id, Id) -> ()`.
#[inline]
pub(super) unsafe fn msg_void_id_id(obj: Id, selector: Sel, a: Id, b: Id) {
    // SAFETY: Exact non-variadic signature cast for `objc_msgSend`.
    let f: unsafe extern "C" fn(Id, Sel, Id, Id) = unsafe { transmute(objc_msgSend as *const ()) };
    // SAFETY: Caller guarantees receiver and selector signature match.
    unsafe { f(obj, selector, a, b) };
}

/// # Safety
/// `obj` must be null or a valid Objective-C object/class implementing `selector` as `(Id) -> Id`.
#[inline]
pub(super) unsafe fn msg_id_id(obj: Id, selector: Sel, arg: Id) -> Id {
    // SAFETY: Exact non-variadic signature cast for `objc_msgSend`.
    let f: unsafe extern "C" fn(Id, Sel, Id) -> Id =
        unsafe { transmute(objc_msgSend as *const ()) };
    // SAFETY: Caller guarantees receiver and selector signature match.
    unsafe { f(obj, selector, arg) }
}

/// # Safety
/// `obj` must be null or a valid Objective-C object/class implementing `selector` as `(*const c_char) -> Id`.
#[inline]
pub(super) unsafe fn msg_id_cstr(obj: Id, selector: Sel, arg: *const c_char) -> Id {
    // SAFETY: Exact non-variadic signature cast for `objc_msgSend`.
    let f: unsafe extern "C" fn(Id, Sel, *const c_char) -> Id =
        unsafe { transmute(objc_msgSend as *const ()) };
    // SAFETY: Caller guarantees receiver and selector signature match.
    unsafe { f(obj, selector, arg) }
}

/// # Safety
/// `obj` must be null or a valid Objective-C object/class implementing `selector` as `(*const Id, usize) -> Id`.
#[inline]
pub(super) unsafe fn msg_id_ptr_usize(
    obj: Id,
    selector: Sel,
    ptr_arg: *const Id,
    count: usize,
) -> Id {
    // SAFETY: Exact non-variadic signature cast for `objc_msgSend`.
    let f: unsafe extern "C" fn(Id, Sel, *const Id, usize) -> Id =
        unsafe { transmute(objc_msgSend as *const ()) };
    // SAFETY: Caller guarantees receiver and selector signature match.
    unsafe { f(obj, selector, ptr_arg, count) }
}

/// # Safety
/// `obj` must be null or a valid Objective-C object/class implementing `selector` as `(CGRect) -> Id`.
#[inline]
pub(super) unsafe fn msg_id_rect(obj: Id, selector: Sel, rect: CGRect) -> Id {
    // SAFETY: Exact non-variadic signature cast for `objc_msgSend`.
    let f: unsafe extern "C" fn(Id, Sel, CGRect) -> Id =
        unsafe { transmute(objc_msgSend as *const ()) };
    // SAFETY: Caller guarantees receiver and selector signature match.
    unsafe { f(obj, selector, rect) }
}

/// # Safety
/// `obj` must be null or a valid Objective-C object/class implementing
/// `initWithRect:options:owner:userInfo:`.
#[inline]
pub(super) unsafe fn msg_init_tracking_area(
    obj: Id,
    selector: Sel,
    rect: CGRect,
    options: usize,
    owner: Id,
    user_info: Id,
) -> Id {
    // SAFETY: Exact non-variadic signature cast for `objc_msgSend`.
    let f: unsafe extern "C" fn(Id, Sel, CGRect, usize, Id, Id) -> Id =
        unsafe { transmute(objc_msgSend as *const ()) };
    // SAFETY: Caller guarantees receiver and selector signature match.
    unsafe { f(obj, selector, rect, options, owner, user_info) }
}

/// # Safety
/// `obj` must be `NSTimer` class implementing `timerWithTimeInterval:target:selector:userInfo:repeats:`.
#[inline]
pub(super) unsafe fn msg_timer_with_interval(
    obj: Id,
    selector: Sel,
    interval: f64,
    target: Id,
    action: Sel,
    user_info: Id,
    repeats: ObjcBool,
) -> Id {
    // SAFETY: Exact non-variadic signature cast for `objc_msgSend`.
    let f: unsafe extern "C" fn(Id, Sel, f64, Id, Sel, Id, ObjcBool) -> Id =
        unsafe { transmute(objc_msgSend as *const ()) };
    // SAFETY: Caller guarantees receiver and selector signature match.
    unsafe { f(obj, selector, interval, target, action, user_info, repeats) }
}

/// # Safety
/// `obj` must be null or a valid Objective-C object/class implementing `selector` as `() -> usize`.
#[inline]
pub(super) unsafe fn msg_usize(obj: Id, selector: Sel) -> usize {
    // SAFETY: Exact non-variadic signature cast for `objc_msgSend`.
    let f: unsafe extern "C" fn(Id, Sel) -> usize = unsafe { transmute(objc_msgSend as *const ()) };
    // SAFETY: Caller guarantees receiver and selector signature match.
    unsafe { f(obj, selector) }
}

/// # Safety
/// `obj` must be null or a valid Objective-C object/class implementing `selector` as `() -> u16`.
#[inline]
pub(super) unsafe fn msg_u16(obj: Id, selector: Sel) -> u16 {
    // SAFETY: Exact non-variadic signature cast for `objc_msgSend`.
    let f: unsafe extern "C" fn(Id, Sel) -> u16 = unsafe { transmute(objc_msgSend as *const ()) };
    // SAFETY: Caller guarantees receiver and selector signature match.
    unsafe { f(obj, selector) }
}

/// # Safety
/// `obj` must be null or a valid Objective-C object/class implementing `selector` as `(Id) -> ObjcBool`.
#[inline]
pub(super) unsafe fn msg_bool_id(obj: Id, selector: Sel, arg: Id) -> ObjcBool {
    // SAFETY: Exact non-variadic signature cast for `objc_msgSend`.
    let f: unsafe extern "C" fn(Id, Sel, Id) -> ObjcBool =
        unsafe { transmute(objc_msgSend as *const ()) };
    // SAFETY: Caller guarantees receiver and selector signature match.
    unsafe { f(obj, selector, arg) }
}

/// # Safety
/// `obj` must be null or a valid Objective-C object/class implementing `selector` as `() -> isize`.
#[inline]
pub(super) unsafe fn msg_isize(obj: Id, selector: Sel) -> isize {
    // SAFETY: Exact non-variadic signature cast for `objc_msgSend`.
    let f: unsafe extern "C" fn(Id, Sel) -> isize = unsafe { transmute(objc_msgSend as *const ()) };
    // SAFETY: Caller guarantees receiver and selector signature match.
    unsafe { f(obj, selector) }
}

/// # Safety
/// `obj` must be null or a valid Objective-C object/class implementing `selector` as `() -> *const c_char`.
#[inline]
pub(super) unsafe fn msg_cstr(obj: Id, selector: Sel) -> *const c_char {
    // SAFETY: Exact non-variadic signature cast for `objc_msgSend`.
    let f: unsafe extern "C" fn(Id, Sel) -> *const c_char =
        unsafe { transmute(objc_msgSend as *const ()) };
    // SAFETY: Caller guarantees receiver and selector signature match.
    unsafe { f(obj, selector) }
}

/// # Safety
/// `obj` must be null or a valid Objective-C object/class implementing `selector` as `() -> CGPoint`.
#[inline]
pub(super) unsafe fn msg_point(obj: Id, selector: Sel) -> CGPoint {
    // SAFETY: 16-byte `CGPoint` returns in floating-point registers on both `x86_64` and `aarch64`,
    // so `objc_msgSend` is correct on both architectures.
    let f: unsafe extern "C" fn(Id, Sel) -> CGPoint =
        unsafe { transmute(objc_msgSend as *const ()) };
    // SAFETY: Caller guarantees receiver and selector signature match.
    unsafe { f(obj, selector) }
}

/// # Safety
/// `obj` must be null or a valid Objective-C object/class implementing `selector` as `(CGPoint, Id) -> CGPoint`.
#[inline]
pub(super) unsafe fn msg_convert_point(
    obj: Id,
    selector: Sel,
    point: CGPoint,
    from_view: Id,
) -> CGPoint {
    // SAFETY: 16-byte `CGPoint` returns in floating-point registers on both `x86_64` and `aarch64`.
    let f: unsafe extern "C" fn(Id, Sel, CGPoint, Id) -> CGPoint =
        unsafe { transmute(objc_msgSend as *const ()) };
    // SAFETY: Caller guarantees receiver and selector signature match.
    unsafe { f(obj, selector, point, from_view) }
}

/// Creates an autoreleased `NSString` from a static UTF-8 `CStr`.
pub(super) fn ns_string(text: &CStr) -> Id {
    let cls = class(c"NSString");
    if cls.is_null() {
        return ptr::null_mut();
    }
    // SAFETY: `NSString` implements `+stringWithUTF8String:` taking a null-terminated UTF-8 pointer.
    unsafe { msg_id_cstr(cls, sel(c"stringWithUTF8String:"), text.as_ptr()) }
}

/// Copies an `NSString` into an owned Rust `String`.
///
/// # Safety
/// `obj` must be null or a live `NSString` instance.
pub(super) unsafe fn ns_string_to_rust(obj: Id) -> Option<String> {
    if obj.is_null() {
        return None;
    }
    // SAFETY: Caller guarantees `obj` is a valid `NSString`.
    let ptr = unsafe { msg_cstr(obj, sel(c"UTF8String")) };
    if ptr.is_null() {
        return None;
    }
    // SAFETY: `UTF8String` returns a null-terminated UTF-8 C string valid for the current autorelease pool.
    let bytes = unsafe { CStr::from_ptr(ptr) }.to_bytes();
    String::from_utf8(bytes.to_vec()).ok()
}
