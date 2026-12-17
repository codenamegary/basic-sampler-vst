//! End-to-end macOS VST3 `IPlugView` + `NSView` host integration test.
//!
//! Uses `harness = false` so AppKit runs directly on the OS main thread under `cargo test`.

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    macos_test::run();
}

#[cfg(target_os = "macos")]
mod macos_test {
    use std::ffi::{CStr, c_char, c_void};
    use std::mem::transmute;
    use std::ptr;

    type TResult = i32;
    type TBool = u8;
    type Tuid = [u8; 16];
    type Id = *mut c_void;
    type Class = *mut c_void;
    type Sel = *mut c_void;

    const K_RESULT_OK: TResult = 0;

    const fn inline_uid(l1: u32, l2: u32, l3: u32, l4: u32) -> Tuid {
        [
            ((l1 & 0xFF00_0000) >> 24) as u8,
            ((l1 & 0x00FF_0000) >> 16) as u8,
            ((l1 & 0x0000_FF00) >> 8) as u8,
            (l1 & 0x0000_00FF) as u8,
            ((l2 & 0xFF00_0000) >> 24) as u8,
            ((l2 & 0x00FF_0000) >> 16) as u8,
            ((l2 & 0x0000_FF00) >> 8) as u8,
            (l2 & 0x0000_00FF) as u8,
            ((l3 & 0xFF00_0000) >> 24) as u8,
            ((l3 & 0x00FF_0000) >> 16) as u8,
            ((l3 & 0x0000_FF00) >> 8) as u8,
            (l3 & 0x0000_00FF) as u8,
            ((l4 & 0xFF00_0000) >> 24) as u8,
            ((l4 & 0x00FF_0000) >> 16) as u8,
            ((l4 & 0x0000_FF00) >> 8) as u8,
            (l4 & 0x0000_00FF) as u8,
        ]
    }

    const IID_ICOMPONENT: Tuid = inline_uid(0xE831_FF31, 0xF2D5_4301, 0x928E_BBEE, 0x2569_7802);
    const IID_IEDIT_CONTROLLER: Tuid =
        inline_uid(0xDCD7_BBE3, 0x7742_448D, 0xA874_AACC, 0x979C_759E);

    #[repr(C)]
    struct PClassInfo {
        cid: Tuid,
        cardinality: i32,
        category: [u8; 32],
        name: [u8; 64],
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct ViewRect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    struct FUnknownVTable {
        query_interface:
            unsafe extern "system" fn(*mut c_void, *const u8, *mut *mut c_void) -> TResult,
        add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
    }

    #[repr(C)]
    struct IPluginFactoryVTable {
        base: FUnknownVTable,
        get_factory_info: *const c_void,
        count_classes: unsafe extern "system" fn(*mut c_void) -> i32,
        get_class_info: unsafe extern "system" fn(*mut c_void, i32, *mut PClassInfo) -> TResult,
        create_instance: unsafe extern "system" fn(
            *mut c_void,
            *const u8,
            *const u8,
            *mut *mut c_void,
        ) -> TResult,
    }

    #[repr(C)]
    struct IComponentVTable {
        base: FUnknownVTable,
        initialize: unsafe extern "system" fn(*mut c_void, *mut c_void) -> TResult,
        terminate: unsafe extern "system" fn(*mut c_void) -> TResult,
    }

    #[repr(C)]
    struct IEditControllerVTable {
        base: FUnknownVTable,
        initialize: *const c_void,
        terminate: *const c_void,
        set_component_state: *const c_void,
        set_state: *const c_void,
        get_state: *const c_void,
        get_parameter_count: *const c_void,
        get_parameter_info: *const c_void,
        get_param_string_by_value: *const c_void,
        get_param_value_by_string: *const c_void,
        normalized_param_to_plain: *const c_void,
        plain_param_to_normalized: *const c_void,
        get_param_normalized: *const c_void,
        set_param_normalized: *const c_void,
        set_component_handler: *const c_void,
        create_view: unsafe extern "system" fn(*mut c_void, *const u8) -> *mut c_void,
    }

    #[repr(C)]
    struct IPlugViewVTable {
        base: FUnknownVTable,
        is_platform_type_supported: unsafe extern "system" fn(*mut c_void, *const u8) -> TResult,
        attached: unsafe extern "system" fn(*mut c_void, *mut c_void, *const u8) -> TResult,
        removed: unsafe extern "system" fn(*mut c_void) -> TResult,
        on_wheel: *const c_void,
        on_key_down: *const c_void,
        on_key_up: *const c_void,
        get_size: unsafe extern "system" fn(*mut c_void, *mut ViewRect) -> TResult,
        on_size: unsafe extern "system" fn(*mut c_void, *mut ViewRect) -> TResult,
        on_focus: unsafe extern "system" fn(*mut c_void, TBool) -> TResult,
        set_frame: *const c_void,
        can_resize: *const c_void,
        check_size_constraint: *const c_void,
    }

    #[cfg(target_arch = "aarch64")]
    type ObjcBool = bool;
    #[cfg(target_arch = "aarch64")]
    const OBJC_NO: ObjcBool = false;
    #[cfg(target_arch = "aarch64")]
    const OBJC_YES: ObjcBool = true;

    #[cfg(not(target_arch = "aarch64"))]
    type ObjcBool = i8;
    #[cfg(not(target_arch = "aarch64"))]
    const OBJC_NO: ObjcBool = 0;
    #[cfg(not(target_arch = "aarch64"))]
    const OBJC_YES: ObjcBool = 1;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGPoint {
        x: f64,
        y: f64,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGSize {
        width: f64,
        height: f64,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGRect {
        origin: CGPoint,
        size: CGSize,
    }

    impl CGRect {
        const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
            Self {
                origin: CGPoint { x, y },
                size: CGSize { width, height },
            }
        }
    }

    #[link(name = "objc")]
    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> Class;
        fn sel_registerName(name: *const c_char) -> Sel;
        fn objc_autoreleasePoolPush() -> *mut c_void;
        fn objc_autoreleasePoolPop(pool: *mut c_void);
        fn objc_msgSend();
        #[cfg(target_arch = "x86_64")]
        fn objc_msgSend_stret();
    }

    #[link(name = "AppKit", kind = "framework")]
    unsafe extern "C" {}

    fn sel(name: &CStr) -> Sel {
        // SAFETY: `name` is a static null-terminated ASCII selector name.
        unsafe { sel_registerName(name.as_ptr()) }
    }

    fn cls(name: &CStr) -> Class {
        // SAFETY: `name` is a static null-terminated ASCII Objective-C class name.
        unsafe { objc_getClass(name.as_ptr()) }
    }

    unsafe fn msg_id(obj: Id, s: Sel) -> Id {
        // SAFETY: Exact non-variadic cast of `objc_msgSend`.
        let f: unsafe extern "C" fn(Id, Sel) -> Id =
            unsafe { transmute(objc_msgSend as *const ()) };
        // SAFETY: Caller guarantees receiver and selector match.
        unsafe { f(obj, s) }
    }

    unsafe fn msg_void(obj: Id, s: Sel) {
        // SAFETY: Exact non-variadic cast of `objc_msgSend`.
        let f: unsafe extern "C" fn(Id, Sel) = unsafe { transmute(objc_msgSend as *const ()) };
        // SAFETY: Caller guarantees receiver and selector match.
        unsafe { f(obj, s) };
    }

    unsafe fn msg_usize(obj: Id, s: Sel) -> usize {
        // SAFETY: Exact non-variadic cast of `objc_msgSend`.
        let f: unsafe extern "C" fn(Id, Sel) -> usize =
            unsafe { transmute(objc_msgSend as *const ()) };
        // SAFETY: Caller guarantees receiver and selector match.
        unsafe { f(obj, s) }
    }

    unsafe fn msg_isize(obj: Id, s: Sel) -> isize {
        // SAFETY: Exact non-variadic cast of `objc_msgSend`.
        let f: unsafe extern "C" fn(Id, Sel) -> isize =
            unsafe { transmute(objc_msgSend as *const ()) };
        // SAFETY: Caller guarantees receiver and selector match.
        unsafe { f(obj, s) }
    }

    unsafe fn msg_bool_sel(obj: Id, s: Sel, arg: Sel) -> ObjcBool {
        // SAFETY: Exact non-variadic cast of `objc_msgSend`.
        let f: unsafe extern "C" fn(Id, Sel, Sel) -> ObjcBool =
            unsafe { transmute(objc_msgSend as *const ()) };
        // SAFETY: Caller guarantees receiver and selector match.
        unsafe { f(obj, s, arg) }
    }

    unsafe fn msg_id_usize(obj: Id, s: Sel, arg: usize) -> Id {
        // SAFETY: Exact non-variadic cast of `objc_msgSend`.
        let f: unsafe extern "C" fn(Id, Sel, usize) -> Id =
            unsafe { transmute(objc_msgSend as *const ()) };
        // SAFETY: Caller guarantees receiver and selector match.
        unsafe { f(obj, s, arg) }
    }

    unsafe fn msg_id_rect(obj: Id, s: Sel, rect: CGRect) -> Id {
        // SAFETY: Exact non-variadic cast of `objc_msgSend`.
        let f: unsafe extern "C" fn(Id, Sel, CGRect) -> Id =
            unsafe { transmute(objc_msgSend as *const ()) };
        // SAFETY: Caller guarantees receiver and selector match.
        unsafe { f(obj, s, rect) }
    }

    unsafe fn msg_void_rect_id(obj: Id, s: Sel, rect: CGRect, arg: Id) {
        // SAFETY: Exact non-variadic cast of `objc_msgSend`.
        let f: unsafe extern "C" fn(Id, Sel, CGRect, Id) =
            unsafe { transmute(objc_msgSend as *const ()) };
        // SAFETY: Caller guarantees receiver and selector match.
        unsafe { f(obj, s, rect, arg) };
    }

    unsafe fn msg_id_usize_id(obj: Id, s: Sel, a: usize, b: Id) -> Id {
        // SAFETY: Exact non-variadic cast of `objc_msgSend`.
        let f: unsafe extern "C" fn(Id, Sel, usize, Id) -> Id =
            unsafe { transmute(objc_msgSend as *const ()) };
        // SAFETY: Caller guarantees receiver and selector match.
        unsafe { f(obj, s, a, b) }
    }

    unsafe fn msg_init_window(
        obj: Id,
        s: Sel,
        rect: CGRect,
        style: usize,
        backing: usize,
        defer: ObjcBool,
    ) -> Id {
        // SAFETY: Exact non-variadic cast of `objc_msgSend`.
        let f: unsafe extern "C" fn(Id, Sel, CGRect, usize, usize, ObjcBool) -> Id =
            unsafe { transmute(objc_msgSend as *const ()) };
        // SAFETY: Caller guarantees receiver and selector match.
        unsafe { f(obj, s, rect, style, backing, defer) }
    }

    unsafe fn msg_rect(obj: Id, s: Sel) -> CGRect {
        #[cfg(target_arch = "x86_64")]
        {
            // SAFETY: 32-byte `CGRect` uses `objc_msgSend_stret` on `x86_64`.
            let f: unsafe extern "C" fn(Id, Sel) -> CGRect =
                unsafe { transmute(objc_msgSend_stret as *const ()) };
            // SAFETY: Caller guarantees receiver and selector match.
            unsafe { f(obj, s) }
        }
        #[cfg(not(target_arch = "x86_64"))]
        {
            // SAFETY: On `aarch64`, struct returns use `objc_msgSend`.
            let f: unsafe extern "C" fn(Id, Sel) -> CGRect =
                unsafe { transmute(objc_msgSend as *const ()) };
            // SAFETY: Caller guarantees receiver and selector match.
            unsafe { f(obj, s) }
        }
    }

    pub(super) fn run() {
        // SAFETY: Test runs on the OS main thread (`harness = false`) and exercises the public
        // VST3 entry points and AppKit `NSWindow`/`NSView` lifecycle.
        unsafe {
            let pool = objc_autoreleasePoolPush();

            assert!(sampler::bundleEntry(ptr::null_mut()));
            let factory_ptr = sampler::GetPluginFactory();
            assert!(!factory_ptr.is_null());
            let factory_vt = &*(*(factory_ptr.cast::<*const IPluginFactoryVTable>()));

            let mut class_info = PClassInfo {
                cid: [0; 16],
                cardinality: 0,
                category: [0; 32],
                name: [0; 64],
            };
            assert_eq!((factory_vt.count_classes)(factory_ptr), 1);
            assert_eq!(
                (factory_vt.get_class_info)(factory_ptr, 0, &mut class_info),
                K_RESULT_OK,
            );

            let mut comp_ptr: *mut c_void = ptr::null_mut();
            assert_eq!(
                (factory_vt.create_instance)(
                    factory_ptr,
                    class_info.cid.as_ptr(),
                    IID_ICOMPONENT.as_ptr(),
                    &mut comp_ptr,
                ),
                K_RESULT_OK,
            );
            assert!(!comp_ptr.is_null());
            let comp_vt = &*(*(comp_ptr.cast::<*const IComponentVTable>()));
            assert_eq!((comp_vt.initialize)(comp_ptr, ptr::null_mut()), K_RESULT_OK);

            let mut ctrl_ptr: *mut c_void = ptr::null_mut();
            assert_eq!(
                (comp_vt.base.query_interface)(
                    comp_ptr,
                    IID_IEDIT_CONTROLLER.as_ptr(),
                    &mut ctrl_ptr,
                ),
                K_RESULT_OK,
            );
            let ctrl_vt = &*(*(ctrl_ptr.cast::<*const IEditControllerVTable>()));

            let view_ptr = (ctrl_vt.create_view)(ctrl_ptr, c"editor".as_ptr().cast::<u8>());
            assert!(!view_ptr.is_null());
            let view_vt = &*(*(view_ptr.cast::<*const IPlugViewVTable>()));

            assert_eq!(
                (view_vt.is_platform_type_supported)(view_ptr, c"NSView".as_ptr().cast::<u8>()),
                K_RESULT_OK,
            );
            assert_ne!(
                (view_vt.is_platform_type_supported)(view_ptr, c"HWND".as_ptr().cast::<u8>()),
                K_RESULT_OK,
            );

            let mut initial_size = ViewRect::default();
            assert_eq!((view_vt.get_size)(view_ptr, &mut initial_size), K_RESULT_OK);
            let width = initial_size.right - initial_size.left;
            let height = initial_size.bottom - initial_size.top;
            assert_eq!((width, height), (1020, 640));

            // Initialize AppKit and host an offscreen NSWindow.
            let app = msg_id(cls(c"NSApplication"), sel(c"sharedApplication"));
            assert!(!app.is_null());

            let win_rect = CGRect::new(0.0, 0.0, f64::from(width), f64::from(height));
            let win_alloc = msg_id(cls(c"NSWindow"), sel(c"alloc"));
            let window = msg_init_window(
                win_alloc,
                sel(c"initWithContentRect:styleMask:backing:defer:"),
                win_rect,
                0, // NSWindowStyleMaskBorderless
                2, // NSBackingStoreBuffered
                OBJC_NO,
            );
            assert!(!window.is_null());
            let content_view = msg_id(window, sel(c"contentView"));
            assert!(!content_view.is_null());

            // Attach the plugin view to the host NSView.
            assert_eq!(
                (view_vt.attached)(view_ptr, content_view, c"NSView".as_ptr().cast::<u8>()),
                K_RESULT_OK,
            );

            let subviews = msg_id(content_view, sel(c"subviews"));
            assert_eq!(msg_usize(subviews, sel(c"count")), 1);
            let child_view = msg_id_usize(subviews, sel(c"objectAtIndex:"), 0);
            assert!(!child_view.is_null());

            let child_bounds = msg_rect(child_view, sel(c"bounds"));
            assert!((child_bounds.size.width - f64::from(width)).abs() < 0.5);
            assert!((child_bounds.size.height - f64::from(height)).abs() < 0.5);

            // Verify cursor lifecycle selectors are registered and all NSCursor shapes resolve.
            assert_eq!(
                msg_bool_sel(
                    child_view,
                    sel(c"respondsToSelector:"),
                    sel(c"cursorUpdate:")
                ),
                OBJC_YES,
            );
            assert_eq!(
                msg_bool_sel(
                    child_view,
                    sel(c"respondsToSelector:"),
                    sel(c"mouseExited:")
                ),
                OBJC_YES,
            );
            let cursor_cls = cls(c"NSCursor");
            assert!(!cursor_cls.is_null());
            for name in [
                c"arrowCursor",
                c"pointingHandCursor",
                c"resizeLeftRightCursor",
                c"resizeUpDownCursor",
                c"openHandCursor",
                c"closedHandCursor",
                c"IBeamCursor",
                c"operationNotAllowedCursor",
            ] {
                let cursor_obj = msg_id(cursor_cls, sel(name));
                assert!(!cursor_obj.is_null(), "NSCursor missing selector {name:?}");
            }

            // Render the NSView into an NSBitmapImageRep and verify orientation + RGB channel order.
            let rep = msg_id_rect(
                child_view,
                sel(c"bitmapImageRepForCachingDisplayInRect:"),
                child_bounds,
            );
            assert!(!rep.is_null());
            msg_void_rect_id(
                child_view,
                sel(c"cacheDisplayInRect:toBitmapImageRep:"),
                child_bounds,
                rep,
            );

            let px_w = usize::try_from(msg_isize(rep, sel(c"pixelsWide"))).expect("positive width");
            let px_h =
                usize::try_from(msg_isize(rep, sel(c"pixelsHigh"))).expect("positive height");
            let spp =
                usize::try_from(msg_isize(rep, sel(c"samplesPerPixel"))).expect("positive spp");
            let bpr = usize::try_from(msg_isize(rep, sel(c"bytesPerRow"))).expect("positive bpr");
            let data = msg_id(rep, sel(c"bitmapData")).cast::<u8>();
            assert!(!data.is_null());
            assert!(px_w >= 1020 && px_h >= 640 && spp >= 3);

            let sample_rgb = |vx: usize, vy: usize| -> (u8, u8, u8) {
                let rx = vx * px_w / 1020;
                let ry = vy * px_h / 640;
                let offset = ry * bpr + rx * spp;
                (
                    *data.add(offset),
                    *data.add(offset + 1),
                    *data.add(offset + 2),
                )
            };

            // Topbar corner should match the satin-white hardware faceplate.
            let (tr, tg, tb) = sample_rgb(4, 4);
            assert!(
                tr > 220 && tg > 220 && tb > 220,
                "expected satin-white header at top-left (4,4), got rgb=({tr},{tg},{tb})"
            );

            // Upper OLED waveform screen should be dark charcoal (proves view is right-side-up).
            let (wr, wg, wb) = sample_rgb(520, 120);
            assert!(
                wr < 60 && wg < 60 && wb < 70,
                "expected dark OLED waveform screen at (520,120), got rgb=({wr},{wg},{wb})"
            );

            // Bottom piano white key area should be bright ivory.
            let (br, bg, bb) = sample_rgb(40, 600);
            assert!(
                br > 200 && bg > 200 && bb > 200,
                "expected bright piano key at bottom (40,600), got rgb=({br},{bg},{bb})"
            );

            // Count warm orange pixels (Pad 1 accent 0xE68A3E) to verify Red and Blue are not swapped.
            let mut orange_pixels = 0usize;
            for vy in (0..640).step_by(4) {
                for vx in (0..1020).step_by(4) {
                    let (r, g, b) = sample_rgb(vx, vy);
                    if r > 200 && (115..=175).contains(&g) && b < 90 {
                        orange_pixels += 1;
                    }
                }
            }
            assert!(
                orange_pixels >= 20,
                "expected Pad 1 orange accent pixels (non-swapped RGB), found {orange_pixels}"
            );

            // Optional CI visual artifact snapshot.
            if let Ok(snapshot_path) = std::env::var("SAMPLER_MACOS_SNAPSHOT_PATH") {
                let empty_dict = msg_id(cls(c"NSDictionary"), sel(c"dictionary"));
                let png_data = msg_id_usize_id(
                    rep,
                    sel(c"representationUsingType:properties:"),
                    4, // NSBitmapImageFileTypePNG
                    empty_dict,
                );
                assert!(!png_data.is_null(), "PNG encoding failed");
                let bytes_ptr = msg_id(png_data, sel(c"bytes")).cast::<u8>();
                let len = msg_usize(png_data, sel(c"length"));
                assert!(!bytes_ptr.is_null() && len > 0);
                let png_slice = std::slice::from_raw_parts(bytes_ptr, len);
                std::fs::write(&snapshot_path, png_slice).expect("write macOS UI snapshot PNG");
            }

            // Resize and verify child NSView bounds update.
            let mut resized = ViewRect {
                left: 0,
                top: 0,
                right: 900,
                bottom: 560,
            };
            assert_eq!((view_vt.on_size)(view_ptr, &mut resized), K_RESULT_OK);
            let resized_bounds = msg_rect(child_view, sel(c"bounds"));
            assert!((resized_bounds.size.width - 900.0).abs() < 0.5);
            assert!((resized_bounds.size.height - 560.0).abs() < 0.5);

            // Detach and confirm subview removal.
            assert_eq!((view_vt.removed)(view_ptr), K_RESULT_OK);
            let subviews_after = msg_id(content_view, sel(c"subviews"));
            assert_eq!(msg_usize(subviews_after, sel(c"count")), 0);

            // Clean up host window and VST3 objects.
            msg_void(window, sel(c"release"));
            assert_eq!((view_vt.base.release)(view_ptr), 0);
            assert_eq!((comp_vt.terminate)(comp_ptr), K_RESULT_OK);
            assert_eq!((ctrl_vt.base.release)(ctrl_ptr), 1);
            assert_eq!((comp_vt.base.release)(comp_ptr), 0);
            (factory_vt.base.release)(factory_ptr);
            assert!(sampler::bundleExit());

            objc_autoreleasePoolPop(pool);
        }

        println!("macos_window integration test passed");
    }
}
