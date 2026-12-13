//! Single-component `SamplerPlugin` struct, `FUnknown` dispatch, and static COM vtables.

use std::cell::UnsafeCell;
use std::ffi::c_void;
use std::mem::offset_of;
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, Ordering};

use super::abi::{
    FUnknown, FUnknownVTable, IAudioProcessorVTable, IComponentVTable, IEditControllerVTable,
    IID_FUNKNOWN, IID_IAUDIO_PROCESSOR, IID_ICOMPONENT, IID_IEDIT_CONTROLLER, IID_IPLUGIN_BASE,
    IID_IPROCESS_CONTEXT_REQUIREMENTS, IProcessContextRequirementsVTable, K_ARR_STEREO,
    K_INVALID_ARGUMENT, K_NO_INTERFACE, K_RESULT_OK, ParamId, TResult, uid_eq,
};
use super::{component, controller, processor};
use crate::bridge::SharedAudioBridge;
use crate::sampler::SamplerEngine;

pub(super) const PARAM_GAIN_ID: ParamId = 0;

pub(super) struct AudioState {
    pub(super) engine: SamplerEngine,
    pub(super) synced_revision: u64,
}

#[repr(C)]
pub(super) struct SamplerPlugin {
    component_vtable: *const IComponentVTable,
    processor_vtable: *const IAudioProcessorVTable,
    controller_vtable: *const IEditControllerVTable,
    context_req_vtable: *const IProcessContextRequirementsVTable,
    ref_count: AtomicU32,
    pub(super) initialized: AtomicBool,
    pub(super) active: AtomicBool,
    pub(super) input_bus_active: [AtomicBool; 2],
    pub(super) output_bus_active: AtomicBool,
    pub(super) event_bus_active: AtomicBool,
    pub(super) input_arrangements: [AtomicU64; 2],
    pub(super) output_arrangement: AtomicU64,
    pub(super) bridge: Arc<SharedAudioBridge>,
    pub(super) component_handler: AtomicPtr<FUnknown>,
    pub(super) audio: UnsafeCell<AudioState>,
}

// SAFETY: All control fields use atomics or `SharedAudioBridge`, and the VST3 specification
// guarantees UI-thread lifecycle calls (setupProcessing/setActive/setProcessing) never run
// concurrently with real-time audio-thread process() calls on `audio`.
unsafe impl Send for SamplerPlugin {}
// SAFETY: Shared access through COM pointers only mutates atomics/bridge or accesses
// `audio` according to the VST3 single-writer threading contract described above.
unsafe impl Sync for SamplerPlugin {}

impl SamplerPlugin {
    pub(super) fn new() -> Self {
        Self {
            component_vtable: &COMPONENT_VTABLE,
            processor_vtable: &PROCESSOR_VTABLE,
            controller_vtable: &CONTROLLER_VTABLE,
            context_req_vtable: &CONTEXT_REQ_VTABLE,
            ref_count: AtomicU32::new(0),
            initialized: AtomicBool::new(false),
            active: AtomicBool::new(false),
            input_bus_active: [AtomicBool::new(true), AtomicBool::new(true)],
            output_bus_active: AtomicBool::new(true),
            event_bus_active: AtomicBool::new(true),
            input_arrangements: [AtomicU64::new(K_ARR_STEREO), AtomicU64::new(K_ARR_STEREO)],
            output_arrangement: AtomicU64::new(K_ARR_STEREO),
            bridge: Arc::new(SharedAudioBridge::new()),
            component_handler: AtomicPtr::new(ptr::null_mut()),
            audio: UnsafeCell::new(AudioState {
                engine: SamplerEngine::default(),
                synced_revision: 0,
            }),
        }
    }

    pub(super) fn gain(&self) -> f64 {
        self.bridge.gain()
    }

    pub(super) fn set_gain(&self, value: f64) {
        self.bridge.set_gain(value);
    }

    pub(super) fn input_channel_count(&self, index: usize) -> i32 {
        i32::try_from(
            self.input_arrangements[index]
                .load(Ordering::Relaxed)
                .count_ones(),
        )
        .unwrap_or(2)
    }

    pub(super) fn output_channel_count(&self) -> i32 {
        i32::try_from(self.output_arrangement.load(Ordering::Relaxed).count_ones()).unwrap_or(2)
    }

    pub(super) fn release_component_handler(&self) {
        let old = self
            .component_handler
            .swap(ptr::null_mut(), Ordering::AcqRel);
        if !old.is_null() {
            // SAFETY: `old` is a live COM `FUnknown` pointer retained via `add_ref`
            // in `ctrl_set_component_handler` and uniquely swapped out here.
            unsafe {
                ((*(*old).vtable).release)(old.cast::<c_void>());
            }
        }
    }
}

impl Drop for SamplerPlugin {
    fn drop(&mut self) {
        self.release_component_handler();
    }
}

#[inline]
pub(super) fn from_component(this: *mut c_void) -> *mut SamplerPlugin {
    this.cast::<SamplerPlugin>()
}

#[inline]
pub(super) unsafe fn from_processor(this: *mut c_void) -> *mut SamplerPlugin {
    // SAFETY: Caller passes a valid `IAudioProcessor` interface pointer pointing
    // to the `processor_vtable` field inside a `SamplerPlugin` allocation.
    unsafe {
        this.cast::<u8>()
            .sub(offset_of!(SamplerPlugin, processor_vtable))
    }
    .cast::<SamplerPlugin>()
}

#[inline]
pub(super) unsafe fn from_controller(this: *mut c_void) -> *mut SamplerPlugin {
    // SAFETY: Caller passes a valid `IEditController` interface pointer pointing
    // to the `controller_vtable` field inside a `SamplerPlugin` allocation.
    unsafe {
        this.cast::<u8>()
            .sub(offset_of!(SamplerPlugin, controller_vtable))
    }
    .cast::<SamplerPlugin>()
}

#[inline]
pub(super) unsafe fn from_context_req(this: *mut c_void) -> *mut SamplerPlugin {
    // SAFETY: Caller passes a valid `IProcessContextRequirements` pointer pointing
    // to the `context_req_vtable` field inside a `SamplerPlugin` allocation.
    unsafe {
        this.cast::<u8>()
            .sub(offset_of!(SamplerPlugin, context_req_vtable))
    }
    .cast::<SamplerPlugin>()
}

pub(super) unsafe fn plugin_query_interface(
    plugin: *mut SamplerPlugin,
    iid: *const u8,
    obj: *mut *mut c_void,
) -> TResult {
    if obj.is_null() || iid.is_null() {
        return K_INVALID_ARGUMENT;
    }

    // SAFETY: `iid` was checked non-null and points to a 16-byte VST3 TUID per COM contract.
    let iface_ptr = unsafe {
        if uid_eq(iid, &IID_FUNKNOWN)
            || uid_eq(iid, &IID_IPLUGIN_BASE)
            || uid_eq(iid, &IID_ICOMPONENT)
        {
            ptr::addr_of_mut!((*plugin).component_vtable).cast::<c_void>()
        } else if uid_eq(iid, &IID_IAUDIO_PROCESSOR) {
            ptr::addr_of_mut!((*plugin).processor_vtable).cast::<c_void>()
        } else if uid_eq(iid, &IID_IEDIT_CONTROLLER) {
            ptr::addr_of_mut!((*plugin).controller_vtable).cast::<c_void>()
        } else if uid_eq(iid, &IID_IPROCESS_CONTEXT_REQUIREMENTS) {
            ptr::addr_of_mut!((*plugin).context_req_vtable).cast::<c_void>()
        } else {
            *obj = ptr::null_mut();
            return K_NO_INTERFACE;
        }
    };

    // SAFETY: `plugin` is a valid heap-allocated `SamplerPlugin` and `obj` is non-null.
    unsafe {
        (*plugin).ref_count.fetch_add(1, Ordering::Relaxed);
        *obj = iface_ptr;
    }
    K_RESULT_OK
}

unsafe fn plugin_add_ref(plugin: *mut SamplerPlugin) -> u32 {
    // SAFETY: `plugin` is a live `SamplerPlugin` with ref_count >= 1.
    unsafe { (*plugin).ref_count.fetch_add(1, Ordering::Relaxed) + 1 }
}

unsafe fn plugin_release(plugin: *mut SamplerPlugin) -> u32 {
    // SAFETY: `plugin` is a live `SamplerPlugin` allocated via `Box::into_raw`.
    let prev = unsafe { (*plugin).ref_count.fetch_sub(1, Ordering::Release) };
    if prev == 1 {
        std::sync::atomic::fence(Ordering::Acquire);
        // SAFETY: Reference count reached zero and the acquire fence synchronizes
        // with all prior release decrements, giving unique ownership to drop.
        unsafe { drop(Box::from_raw(plugin)) };
        0
    } else {
        prev - 1
    }
}

// --- FUnknown trampolines per interface ---

unsafe extern "system" fn comp_query_interface(
    this: *mut c_void,
    iid: *const u8,
    obj: *mut *mut c_void,
) -> TResult {
    // SAFETY: `this` is an `IComponent` interface pointer created by `PluginFactory`.
    unsafe { plugin_query_interface(from_component(this), iid, obj) }
}
unsafe extern "system" fn comp_add_ref(this: *mut c_void) -> u32 {
    // SAFETY: `this` is a live `IComponent` interface pointer.
    unsafe { plugin_add_ref(from_component(this)) }
}
unsafe extern "system" fn comp_release(this: *mut c_void) -> u32 {
    // SAFETY: `this` is a live `IComponent` interface pointer.
    unsafe { plugin_release(from_component(this)) }
}

unsafe extern "system" fn proc_query_interface(
    this: *mut c_void,
    iid: *const u8,
    obj: *mut *mut c_void,
) -> TResult {
    // SAFETY: `this` is an `IAudioProcessor` interface pointer returned by `queryInterface`.
    unsafe { plugin_query_interface(from_processor(this), iid, obj) }
}
unsafe extern "system" fn proc_add_ref(this: *mut c_void) -> u32 {
    // SAFETY: `this` is a live `IAudioProcessor` interface pointer.
    unsafe { plugin_add_ref(from_processor(this)) }
}
unsafe extern "system" fn proc_release(this: *mut c_void) -> u32 {
    // SAFETY: `this` is a live `IAudioProcessor` interface pointer.
    unsafe { plugin_release(from_processor(this)) }
}

unsafe extern "system" fn ctrl_query_interface(
    this: *mut c_void,
    iid: *const u8,
    obj: *mut *mut c_void,
) -> TResult {
    // SAFETY: `this` is an `IEditController` interface pointer returned by `queryInterface`.
    unsafe { plugin_query_interface(from_controller(this), iid, obj) }
}
unsafe extern "system" fn ctrl_add_ref(this: *mut c_void) -> u32 {
    // SAFETY: `this` is a live `IEditController` interface pointer.
    unsafe { plugin_add_ref(from_controller(this)) }
}
unsafe extern "system" fn ctrl_release(this: *mut c_void) -> u32 {
    // SAFETY: `this` is a live `IEditController` interface pointer.
    unsafe { plugin_release(from_controller(this)) }
}

unsafe extern "system" fn ctx_query_interface(
    this: *mut c_void,
    iid: *const u8,
    obj: *mut *mut c_void,
) -> TResult {
    // SAFETY: `this` is an `IProcessContextRequirements` pointer returned by `queryInterface`.
    unsafe { plugin_query_interface(from_context_req(this), iid, obj) }
}
unsafe extern "system" fn ctx_add_ref(this: *mut c_void) -> u32 {
    // SAFETY: `this` is a live `IProcessContextRequirements` interface pointer.
    unsafe { plugin_add_ref(from_context_req(this)) }
}
unsafe extern "system" fn ctx_release(this: *mut c_void) -> u32 {
    // SAFETY: `this` is a live `IProcessContextRequirements` interface pointer.
    unsafe { plugin_release(from_context_req(this)) }
}

// --- Static VTables ---

static COMPONENT_VTABLE: IComponentVTable = IComponentVTable {
    base: FUnknownVTable {
        query_interface: comp_query_interface,
        add_ref: comp_add_ref,
        release: comp_release,
    },
    initialize: component::comp_initialize,
    terminate: component::comp_terminate,
    get_controller_class_id: component::comp_get_controller_class_id,
    set_io_mode: component::comp_set_io_mode,
    get_bus_count: component::comp_get_bus_count,
    get_bus_info: component::comp_get_bus_info,
    get_routing_info: component::comp_get_routing_info,
    activate_bus: component::comp_activate_bus,
    set_active: component::comp_set_active,
    set_state: component::comp_set_state,
    get_state: component::comp_get_state,
};

static PROCESSOR_VTABLE: IAudioProcessorVTable = IAudioProcessorVTable {
    base: FUnknownVTable {
        query_interface: proc_query_interface,
        add_ref: proc_add_ref,
        release: proc_release,
    },
    set_bus_arrangements: processor::proc_set_bus_arrangements,
    get_bus_arrangement: processor::proc_get_bus_arrangement,
    can_process_sample_size: processor::proc_can_process_sample_size,
    get_latency_samples: processor::proc_get_latency_samples,
    setup_processing: processor::proc_setup_processing,
    set_processing: processor::proc_set_processing,
    process: processor::proc_process,
    get_tail_samples: processor::proc_get_tail_samples,
};

static CONTROLLER_VTABLE: IEditControllerVTable = IEditControllerVTable {
    base: FUnknownVTable {
        query_interface: ctrl_query_interface,
        add_ref: ctrl_add_ref,
        release: ctrl_release,
    },
    initialize: controller::ctrl_initialize,
    terminate: controller::ctrl_terminate,
    set_component_state: controller::ctrl_set_component_state,
    set_state: controller::ctrl_set_state,
    get_state: controller::ctrl_get_state,
    get_parameter_count: controller::ctrl_get_parameter_count,
    get_parameter_info: controller::ctrl_get_parameter_info,
    get_param_string_by_value: controller::ctrl_get_param_string_by_value,
    get_param_value_by_string: controller::ctrl_get_param_value_by_string,
    normalized_param_to_plain: controller::ctrl_normalized_param_to_plain,
    plain_param_to_normalized: controller::ctrl_plain_param_to_normalized,
    get_param_normalized: controller::ctrl_get_param_normalized,
    set_param_normalized: controller::ctrl_set_param_normalized,
    set_component_handler: controller::ctrl_set_component_handler,
    create_view: controller::ctrl_create_view,
};

static CONTEXT_REQ_VTABLE: IProcessContextRequirementsVTable = IProcessContextRequirementsVTable {
    base: FUnknownVTable {
        query_interface: ctx_query_interface,
        add_ref: ctx_add_ref,
        release: ctx_release,
    },
    get_process_context_requirements: controller::ctx_get_process_context_requirements,
};
