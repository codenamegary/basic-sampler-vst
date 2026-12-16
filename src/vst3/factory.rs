//! `IPluginFactory3` singleton and plugin class metadata.

use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicU32, Ordering};

use super::abi::{
    FUnknownVTable, IID_FUNKNOWN, IID_IPLUGIN_FACTORY, IID_IPLUGIN_FACTORY2, IID_IPLUGIN_FACTORY3,
    IPluginFactory3VTable, K_FACTORY_UNICODE, K_INVALID_ARGUMENT, K_MANY_INSTANCES, K_NO_INTERFACE,
    K_RESULT_OK, K_SIMPLE_MODE_SUPPORTED, PClassInfo, PClassInfo2, PClassInfoW, PFactoryInfo,
    TResult, Tuid, copy_ascii, copy_utf16, inline_uid, uid_eq,
};
use super::plugin::{SamplerPlugin, plugin_query_interface};

pub(super) const SAMPLER_CID: Tuid = inline_uid(0x5341_4D50, 0x4C45_5231, 0x5349_4E45, 0x5741_5645);

const VENDOR: &str = "Sampler Dev";
const URL: &str = "https://github.com/codenamegary/basic-sampler-vst";
const EMAIL: &str = "dev@localhost";
const PLUGIN_NAME: &str = "Sampler";
const PLUGIN_VERSION: &str = env!("CARGO_PKG_VERSION");
const SDK_VERSION: &str = "VST 3.7.0";
const CATEGORY_AUDIO_MODULE: &str = "Audio Module Class";
const SUBCATEGORY_SAMPLER: &str = "Instrument|Sampler";

#[repr(C)]
struct PluginFactory {
    vtable: *const IPluginFactory3VTable,
    ref_count: AtomicU32,
}

// SAFETY: `vtable` points to an immutable static `IPluginFactory3VTable`, and
// `ref_count` is updated atomically. The factory itself is never deallocated.
unsafe impl Sync for PluginFactory {}

static PLUGIN_FACTORY: PluginFactory = PluginFactory {
    vtable: &FACTORY_VTABLE,
    ref_count: AtomicU32::new(0),
};

pub(crate) fn get_plugin_factory() -> *mut c_void {
    PLUGIN_FACTORY.ref_count.fetch_add(1, Ordering::Relaxed);
    ptr::addr_of!(PLUGIN_FACTORY) as *mut c_void
}

unsafe extern "system" fn factory_query_interface(
    this: *mut c_void,
    iid: *const u8,
    obj: *mut *mut c_void,
) -> TResult {
    if obj.is_null() || iid.is_null() {
        return K_INVALID_ARGUMENT;
    }
    // SAFETY: `iid` was checked non-null and points to a 16-byte VST3 TUID per COM contract.
    let supported = unsafe {
        uid_eq(iid, &IID_FUNKNOWN)
            || uid_eq(iid, &IID_IPLUGIN_FACTORY)
            || uid_eq(iid, &IID_IPLUGIN_FACTORY2)
            || uid_eq(iid, &IID_IPLUGIN_FACTORY3)
    };
    if supported {
        // SAFETY: `this` is `&PLUGIN_FACTORY` and `obj` is non-null.
        unsafe {
            factory_add_ref(this);
            *obj = this;
        }
        K_RESULT_OK
    } else {
        // SAFETY: `obj` was checked non-null.
        unsafe { *obj = ptr::null_mut() };
        K_NO_INTERFACE
    }
}

unsafe extern "system" fn factory_add_ref(this: *mut c_void) -> u32 {
    // SAFETY: `this` is a valid pointer to `PLUGIN_FACTORY`.
    let factory = unsafe { &*(this.cast::<PluginFactory>()) };
    factory.ref_count.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn factory_release(this: *mut c_void) -> u32 {
    // SAFETY: `this` is a valid pointer to `PLUGIN_FACTORY`.
    let factory = unsafe { &*(this.cast::<PluginFactory>()) };
    let prev = factory
        .ref_count
        .update(Ordering::Relaxed, Ordering::Relaxed, |n| {
            n.saturating_sub(1)
        });
    prev.saturating_sub(1)
}

unsafe extern "system" fn factory_get_factory_info(
    _this: *mut c_void,
    info: *mut PFactoryInfo,
) -> TResult {
    if info.is_null() {
        return K_INVALID_ARGUMENT;
    }
    // SAFETY: `info` was checked non-null and points to writable host memory.
    let out = unsafe { &mut *info };
    copy_ascii(&mut out.vendor, VENDOR);
    copy_ascii(&mut out.url, URL);
    copy_ascii(&mut out.email, EMAIL);
    out.flags = K_FACTORY_UNICODE;
    K_RESULT_OK
}

unsafe extern "system" fn factory_count_classes(_this: *mut c_void) -> i32 {
    1
}

unsafe extern "system" fn factory_get_class_info(
    _this: *mut c_void,
    index: i32,
    info: *mut PClassInfo,
) -> TResult {
    if info.is_null() || index != 0 {
        return K_INVALID_ARGUMENT;
    }
    // SAFETY: `info` was checked non-null and points to writable host memory.
    let out = unsafe { &mut *info };
    out.cid = SAMPLER_CID;
    out.cardinality = K_MANY_INSTANCES;
    copy_ascii(&mut out.category, CATEGORY_AUDIO_MODULE);
    copy_ascii(&mut out.name, PLUGIN_NAME);
    K_RESULT_OK
}

unsafe extern "system" fn factory_get_class_info2(
    _this: *mut c_void,
    index: i32,
    info: *mut PClassInfo2,
) -> TResult {
    if info.is_null() || index != 0 {
        return K_INVALID_ARGUMENT;
    }
    // SAFETY: `info` was checked non-null and points to writable host memory.
    let out = unsafe { &mut *info };
    out.cid = SAMPLER_CID;
    out.cardinality = K_MANY_INSTANCES;
    copy_ascii(&mut out.category, CATEGORY_AUDIO_MODULE);
    copy_ascii(&mut out.name, PLUGIN_NAME);
    out.class_flags = K_SIMPLE_MODE_SUPPORTED;
    copy_ascii(&mut out.sub_categories, SUBCATEGORY_SAMPLER);
    copy_ascii(&mut out.vendor, VENDOR);
    copy_ascii(&mut out.version, PLUGIN_VERSION);
    copy_ascii(&mut out.sdk_version, SDK_VERSION);
    K_RESULT_OK
}

unsafe extern "system" fn factory_get_class_info_unicode(
    _this: *mut c_void,
    index: i32,
    info: *mut PClassInfoW,
) -> TResult {
    if info.is_null() || index != 0 {
        return K_INVALID_ARGUMENT;
    }
    // SAFETY: `info` was checked non-null and points to writable host memory.
    let out = unsafe { &mut *info };
    out.cid = SAMPLER_CID;
    out.cardinality = K_MANY_INSTANCES;
    copy_ascii(&mut out.category, CATEGORY_AUDIO_MODULE);
    copy_utf16(&mut out.name, PLUGIN_NAME);
    out.class_flags = K_SIMPLE_MODE_SUPPORTED;
    copy_ascii(&mut out.sub_categories, SUBCATEGORY_SAMPLER);
    copy_utf16(&mut out.vendor, VENDOR);
    copy_utf16(&mut out.version, PLUGIN_VERSION);
    copy_utf16(&mut out.sdk_version, SDK_VERSION);
    K_RESULT_OK
}

unsafe extern "system" fn factory_create_instance(
    _this: *mut c_void,
    cid: *const u8,
    iid: *const u8,
    obj: *mut *mut c_void,
) -> TResult {
    if obj.is_null() || cid.is_null() || iid.is_null() {
        return K_INVALID_ARGUMENT;
    }
    // SAFETY: `obj` was checked non-null.
    unsafe { *obj = ptr::null_mut() };

    // SAFETY: `cid` was checked non-null and points to a 16-byte VST3 TUID per COM contract.
    if !unsafe { uid_eq(cid, &SAMPLER_CID) } {
        return K_NO_INTERFACE;
    }

    let plugin = Box::into_raw(Box::new(SamplerPlugin::new()));
    // SAFETY: `plugin` is freshly allocated and `iid`/`obj` were checked non-null.
    let res = unsafe { plugin_query_interface(plugin, iid, obj) };
    if res != K_RESULT_OK {
        // SAFETY: `query_interface` failed, so ref_count is 0 and we retain unique ownership.
        unsafe { drop(Box::from_raw(plugin)) };
    }
    res
}

unsafe extern "system" fn factory_set_host_context(
    _this: *mut c_void,
    _context: *mut c_void,
) -> TResult {
    K_RESULT_OK
}

static FACTORY_VTABLE: IPluginFactory3VTable = IPluginFactory3VTable {
    base: FUnknownVTable {
        query_interface: factory_query_interface,
        add_ref: factory_add_ref,
        release: factory_release,
    },
    get_factory_info: factory_get_factory_info,
    count_classes: factory_count_classes,
    get_class_info: factory_get_class_info,
    create_instance: factory_create_instance,
    get_class_info2: factory_get_class_info2,
    get_class_info_unicode: factory_get_class_info_unicode,
    set_host_context: factory_set_host_context,
};
