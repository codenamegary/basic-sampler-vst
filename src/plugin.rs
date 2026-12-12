//! Single-component VST3 sampler plugin (`IComponent` + `IAudioProcessor` + `IEditController`)
//! and `IPluginFactory3` singleton.

use std::cell::UnsafeCell;
use std::ffi::{CStr, c_void};
use std::mem::offset_of;
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, Ordering};

use crate::sampler::SamplerEngine;
use crate::ui::{DEFAULT_GAIN, SharedAudioBridge, UiNoteEvent};
use crate::view::SamplerView;
use crate::vst3::{
    AudioBusBuffers, BusInfo, Event, FUnknown, FUnknownVTable, IAudioProcessorVTable, IBStream,
    IComponentVTable, IEditControllerVTable, IEventList, IID_FUNKNOWN, IID_IAUDIO_PROCESSOR,
    IID_ICOMPONENT, IID_IEDIT_CONTROLLER, IID_IPLUGIN_BASE, IID_IPLUGIN_FACTORY,
    IID_IPLUGIN_FACTORY2, IID_IPLUGIN_FACTORY3, IID_IPROCESS_CONTEXT_REQUIREMENTS,
    IPluginFactory3VTable, IProcessContextRequirementsVTable, K_ARR_STEREO, K_BUS_AUX,
    K_BUS_DEFAULT_ACTIVE, K_BUS_INPUT, K_BUS_MAIN, K_BUS_OUTPUT, K_EVENT_NOTE_OFF, K_EVENT_NOTE_ON,
    K_FACTORY_UNICODE, K_INVALID_ARGUMENT, K_MANY_INSTANCES, K_MEDIA_AUDIO, K_MEDIA_EVENT,
    K_NO_INTERFACE, K_NOT_IMPLEMENTED, K_PARAM_CAN_AUTOMATE, K_RESULT_FALSE, K_RESULT_OK,
    K_RESULT_TRUE, K_SAMPLE_32, K_SAMPLE_64, K_SIMPLE_MODE_SUPPORTED, PClassInfo, PClassInfo2,
    PClassInfoW, PFactoryInfo, ParamId, ParamValue, ParameterInfo, ProcessData, ProcessSetup,
    RoutingInfo, SpeakerArrangement, String128, TBool, TResult, Tuid, copy_ascii, copy_utf16,
    inline_uid, uid_eq,
};

pub(crate) const SAMPLER_CID: Tuid = inline_uid(0x5341_4D50, 0x4C45_5231, 0x5349_4E45, 0x5741_5645);

const VENDOR: &str = "Sampler Dev";
const URL: &str = "https://github.com/codenamegary/sampler";
const EMAIL: &str = "dev@localhost";
const PLUGIN_NAME: &str = "Sampler";
const PLUGIN_VERSION: &str = "0.2.0";
const SDK_VERSION: &str = "VST 3.7.0";
const CATEGORY_AUDIO_MODULE: &str = "Audio Module Class";
const SUBCATEGORY_SAMPLER: &str = "Instrument|Sampler";

const PARAM_GAIN_ID: ParamId = 0;

struct AudioState {
    engine: SamplerEngine,
    synced_revision: u64,
}

// ============================================================================
// Single-component VST3 plugin (IComponent + IAudioProcessor + IEditController)
// ============================================================================

#[repr(C)]
pub(crate) struct SamplerPlugin {
    component_vtable: *const IComponentVTable,
    processor_vtable: *const IAudioProcessorVTable,
    controller_vtable: *const IEditControllerVTable,
    context_req_vtable: *const IProcessContextRequirementsVTable,
    ref_count: AtomicU32,
    initialized: AtomicBool,
    active: AtomicBool,
    input_bus_active: [AtomicBool; 2],
    output_bus_active: AtomicBool,
    event_bus_active: AtomicBool,
    input_arrangements: [AtomicU64; 2],
    output_arrangement: AtomicU64,
    bridge: Arc<SharedAudioBridge>,
    component_handler: AtomicPtr<FUnknown>,
    audio: UnsafeCell<AudioState>,
}

// SAFETY: All control fields use atomics or `SharedAudioBridge`, and the VST3 specification
// guarantees UI-thread lifecycle calls (setupProcessing/setActive/setProcessing) never run
// concurrently with real-time audio-thread process() calls on `audio`.
unsafe impl Send for SamplerPlugin {}
// SAFETY: Shared access through COM pointers only mutates atomics/bridge or accesses
// `audio` according to the VST3 single-writer threading contract described above.
unsafe impl Sync for SamplerPlugin {}

impl SamplerPlugin {
    fn new() -> Self {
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

    fn gain(&self) -> f64 {
        self.bridge.gain()
    }

    fn set_gain(&self, value: f64) {
        self.bridge.set_gain(value);
    }

    fn input_channel_count(&self, index: usize) -> i32 {
        i32::try_from(
            self.input_arrangements[index]
                .load(Ordering::Relaxed)
                .count_ones(),
        )
        .unwrap_or(2)
    }

    fn output_channel_count(&self) -> i32 {
        i32::try_from(self.output_arrangement.load(Ordering::Relaxed).count_ones()).unwrap_or(2)
    }

    fn release_component_handler(&self) {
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
fn from_component(this: *mut c_void) -> *mut SamplerPlugin {
    this.cast::<SamplerPlugin>()
}

#[inline]
unsafe fn from_processor(this: *mut c_void) -> *mut SamplerPlugin {
    // SAFETY: Caller passes a valid `IAudioProcessor` interface pointer pointing
    // to the `processor_vtable` field inside a `SamplerPlugin` allocation.
    unsafe {
        this.cast::<u8>()
            .sub(offset_of!(SamplerPlugin, processor_vtable))
    }
    .cast::<SamplerPlugin>()
}

#[inline]
unsafe fn from_controller(this: *mut c_void) -> *mut SamplerPlugin {
    // SAFETY: Caller passes a valid `IEditController` interface pointer pointing
    // to the `controller_vtable` field inside a `SamplerPlugin` allocation.
    unsafe {
        this.cast::<u8>()
            .sub(offset_of!(SamplerPlugin, controller_vtable))
    }
    .cast::<SamplerPlugin>()
}

#[inline]
unsafe fn from_context_req(this: *mut c_void) -> *mut SamplerPlugin {
    // SAFETY: Caller passes a valid `IProcessContextRequirements` pointer pointing
    // to the `context_req_vtable` field inside a `SamplerPlugin` allocation.
    unsafe {
        this.cast::<u8>()
            .sub(offset_of!(SamplerPlugin, context_req_vtable))
    }
    .cast::<SamplerPlugin>()
}

unsafe fn plugin_query_interface(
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

// --- IPluginBase / IComponent ---

unsafe extern "system" fn comp_initialize(this: *mut c_void, _context: *mut c_void) -> TResult {
    // SAFETY: `this` is a live `IComponent` pointer.
    let plugin = unsafe { &*from_component(this) };
    plugin.initialized.store(true, Ordering::Release);
    K_RESULT_OK
}

unsafe extern "system" fn comp_terminate(this: *mut c_void) -> TResult {
    // SAFETY: `this` is a live `IComponent` pointer.
    let plugin = unsafe { &*from_component(this) };
    plugin.initialized.store(false, Ordering::Release);
    plugin.active.store(false, Ordering::Release);
    plugin.release_component_handler();
    K_RESULT_OK
}

unsafe extern "system" fn comp_get_controller_class_id(
    _this: *mut c_void,
    class_id: *mut u8,
) -> TResult {
    if !class_id.is_null() {
        // SAFETY: Host provides a 16-byte writable `TUID` buffer per VST3 spec.
        unsafe { ptr::write_bytes(class_id, 0, 16) };
    }
    K_NOT_IMPLEMENTED
}

unsafe extern "system" fn comp_set_io_mode(_this: *mut c_void, _mode: i32) -> TResult {
    K_RESULT_OK
}

unsafe extern "system" fn comp_get_bus_count(_this: *mut c_void, media_type: i32, dir: i32) -> i32 {
    match (media_type, dir) {
        (K_MEDIA_AUDIO, K_BUS_INPUT) => 2,
        (K_MEDIA_AUDIO, K_BUS_OUTPUT) | (K_MEDIA_EVENT, K_BUS_INPUT) => 1,
        _ => 0,
    }
}

unsafe extern "system" fn comp_get_bus_info(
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

unsafe extern "system" fn comp_get_routing_info(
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

unsafe extern "system" fn comp_activate_bus(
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

unsafe extern "system" fn comp_set_active(this: *mut c_void, state: TBool) -> TResult {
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

unsafe fn read_state_stream(plugin: &SamplerPlugin, stream: *mut IBStream) -> TResult {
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

unsafe extern "system" fn comp_set_state(this: *mut c_void, state: *mut IBStream) -> TResult {
    // SAFETY: `this` is a live `IComponent` pointer and `state` is a host `IBStream` pointer.
    unsafe { read_state_stream(&*from_component(this), state) }
}

unsafe extern "system" fn comp_get_state(this: *mut c_void, state: *mut IBStream) -> TResult {
    // SAFETY: `this` is a live `IComponent` pointer and `state` is a host `IBStream` pointer.
    unsafe { write_state_stream(&*from_component(this), state) }
}

// --- IAudioProcessor ---

unsafe extern "system" fn proc_set_bus_arrangements(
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

unsafe extern "system" fn proc_get_bus_arrangement(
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

unsafe extern "system" fn proc_can_process_sample_size(
    _this: *mut c_void,
    symbolic_sample_size: i32,
) -> TResult {
    if symbolic_sample_size == K_SAMPLE_32 || symbolic_sample_size == K_SAMPLE_64 {
        K_RESULT_TRUE
    } else {
        K_RESULT_FALSE
    }
}

unsafe extern "system" fn proc_get_latency_samples(_this: *mut c_void) -> u32 {
    0
}

unsafe extern "system" fn proc_setup_processing(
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

unsafe extern "system" fn proc_set_processing(this: *mut c_void, state: TBool) -> TResult {
    if state == 0 {
        // SAFETY: `this` is a live `IAudioProcessor` pointer and `process()` is not active
        // during `setProcessing(false)` per VST3 threading rules.
        unsafe { (*(*from_processor(this)).audio.get()).engine.reset() };
    }
    K_RESULT_OK
}

unsafe extern "system" fn proc_process(this: *mut c_void, data_ptr: *mut ProcessData) -> TResult {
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

    let output_active = plugin.output_bus_active.load(Ordering::Relaxed);
    let mut any_nonzero = false;

    if data.symbolic_sample_size == K_SAMPLE_32 {
        // SAFETY: `symbolic_sample_size == K_SAMPLE_32` selects the `buffers32` union field.
        let ch_ptrs = unsafe { out_bus.channel_buffers.buffers32 };
        for i in 0..data.num_samples {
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
                (l as f32, r as f32)
            } else {
                (0.0, 0.0)
            };
            if sl != 0.0 || sr != 0.0 {
                any_nonzero = true;
            }
            if !ch_ptrs.is_null() {
                let sample_idx = usize::try_from(i).unwrap_or(0);
                for ch in 0..num_channels {
                    let val = if ch == 0 {
                        if num_channels == 1 {
                            0.5 * (sl + sr)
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
    } else if data.symbolic_sample_size == K_SAMPLE_64 {
        // SAFETY: `symbolic_sample_size == K_SAMPLE_64` selects the `buffers64` union field.
        let ch_ptrs = unsafe { out_bus.channel_buffers.buffers64 };
        for i in 0..data.num_samples {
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
                engine.next_frame(gain)
            } else {
                (0.0, 0.0)
            };
            if sl != 0.0 || sr != 0.0 {
                any_nonzero = true;
            }
            if !ch_ptrs.is_null() {
                let sample_idx = usize::try_from(i).unwrap_or(0);
                for ch in 0..num_channels {
                    let val = if ch == 0 {
                        if num_channels == 1 {
                            0.5 * (sl + sr)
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

    out_bus.silence_flags = if any_nonzero {
        0
    } else {
        (1u64 << num_channels.min(63)) - 1
    };

    K_RESULT_OK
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

    let recording = plugin.bridge.is_recording();
    let mut peak = 0.0_f32;

    if data.symbolic_sample_size == K_SAMPLE_32 {
        let mut pairs: [(*const f32, *const f32); 2] = [(ptr::null(), ptr::null()); 2];
        let mut pair_count = 0usize;
        for bus in buses.iter().take(valid_buses).flatten() {
            let Ok(in_ch) = usize::try_from(bus.num_channels) else {
                continue;
            };
            // SAFETY: `symbolic_sample_size == K_SAMPLE_32` selects `buffers32`.
            let ch_ptrs = unsafe { bus.channel_buffers.buffers32 };
            if ch_ptrs.is_null() || in_ch == 0 {
                continue;
            }
            // SAFETY: `in_ch >= 1` guarantees channel 0 pointer is readable.
            let ptr_l = unsafe { *ch_ptrs };
            if ptr_l.is_null() {
                continue;
            }
            let ptr_r = if in_ch >= 2 {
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
            plugin.bridge.update_input_peak(0.0);
            return;
        }
        for i in 0..sample_count {
            let mut sl = 0.0_f32;
            let mut sr = 0.0_f32;
            for &(ptr_l, ptr_r) in pairs.iter().take(pair_count) {
                // SAFETY: `ptr_l`/`ptr_r` are non-null and valid for `sample_count` samples.
                unsafe {
                    sl += *ptr_l.add(i);
                    sr += *ptr_r.add(i);
                }
            }
            peak = peak.max(sl.abs()).max(sr.abs());
            if recording {
                plugin.bridge.push_capture_frame(sl, sr);
            }
        }
    } else if data.symbolic_sample_size == K_SAMPLE_64 {
        let mut pairs: [(*const f64, *const f64); 2] = [(ptr::null(), ptr::null()); 2];
        let mut pair_count = 0usize;
        for bus in buses.iter().take(valid_buses).flatten() {
            let Ok(in_ch) = usize::try_from(bus.num_channels) else {
                continue;
            };
            // SAFETY: `symbolic_sample_size == K_SAMPLE_64` selects `buffers64`.
            let ch_ptrs = unsafe { bus.channel_buffers.buffers64 };
            if ch_ptrs.is_null() || in_ch == 0 {
                continue;
            }
            // SAFETY: `in_ch >= 1` guarantees channel 0 pointer is readable.
            let ptr_l = unsafe { *ch_ptrs };
            if ptr_l.is_null() {
                continue;
            }
            let ptr_r = if in_ch >= 2 {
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
            plugin.bridge.update_input_peak(0.0);
            return;
        }
        for i in 0..sample_count {
            let mut sl = 0.0_f32;
            let mut sr = 0.0_f32;
            for &(ptr_l, ptr_r) in pairs.iter().take(pair_count) {
                // SAFETY: `ptr_l`/`ptr_r` are non-null and valid for `sample_count` samples.
                let (l64, r64) = unsafe { (*ptr_l.add(i), *ptr_r.add(i)) };
                sl += l64 as f32;
                sr += r64 as f32;
            }
            peak = peak.max(sl.abs()).max(sr.abs());
            if recording {
                plugin.bridge.push_capture_frame(sl, sr);
            }
        }
    }

    plugin.bridge.update_input_peak(peak);
}

unsafe fn apply_parameter_changes(
    plugin: &SamplerPlugin,
    param_changes: *mut crate::vst3::IParameterChanges,
) {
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

unsafe extern "system" fn proc_get_tail_samples(_this: *mut c_void) -> u32 {
    0
}

// --- IEditController ---

unsafe extern "system" fn ctrl_initialize(this: *mut c_void, _context: *mut c_void) -> TResult {
    // SAFETY: `this` is a live `IEditController` pointer.
    let plugin = unsafe { &*from_controller(this) };
    plugin.initialized.store(true, Ordering::Release);
    K_RESULT_OK
}

unsafe extern "system" fn ctrl_terminate(this: *mut c_void) -> TResult {
    // SAFETY: `this` is a live `IEditController` pointer.
    let plugin = unsafe { &*from_controller(this) };
    plugin.release_component_handler();
    K_RESULT_OK
}

unsafe extern "system" fn ctrl_set_component_state(
    this: *mut c_void,
    state: *mut IBStream,
) -> TResult {
    if state.is_null() {
        return K_RESULT_OK;
    }
    // SAFETY: `this` is a live `IEditController` pointer and `state` is non-null.
    unsafe { read_state_stream(&*from_controller(this), state) }
}

unsafe extern "system" fn ctrl_set_state(_this: *mut c_void, _state: *mut IBStream) -> TResult {
    K_RESULT_OK
}

unsafe extern "system" fn ctrl_get_state(_this: *mut c_void, _state: *mut IBStream) -> TResult {
    K_RESULT_OK
}

unsafe extern "system" fn ctrl_get_parameter_count(_this: *mut c_void) -> i32 {
    1
}

unsafe extern "system" fn ctrl_get_parameter_info(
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

unsafe extern "system" fn ctrl_get_param_string_by_value(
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

unsafe extern "system" fn ctrl_get_param_value_by_string(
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

unsafe extern "system" fn ctrl_normalized_param_to_plain(
    _this: *mut c_void,
    _id: ParamId,
    value_normalized: ParamValue,
) -> ParamValue {
    value_normalized.clamp(0.0, 1.0) * 100.0
}

unsafe extern "system" fn ctrl_plain_param_to_normalized(
    _this: *mut c_void,
    _id: ParamId,
    plain_value: ParamValue,
) -> ParamValue {
    (plain_value / 100.0).clamp(0.0, 1.0)
}

unsafe extern "system" fn ctrl_get_param_normalized(this: *mut c_void, id: ParamId) -> ParamValue {
    if id != PARAM_GAIN_ID {
        return 0.0;
    }
    // SAFETY: `this` is a live `IEditController` pointer.
    unsafe { (*from_controller(this)).gain() }
}

unsafe extern "system" fn ctrl_set_param_normalized(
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

unsafe extern "system" fn ctrl_set_component_handler(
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

unsafe extern "system" fn ctrl_create_view(this: *mut c_void, name: *const u8) -> *mut c_void {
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

// --- IProcessContextRequirements ---

unsafe extern "system" fn ctx_get_process_context_requirements(_this: *mut c_void) -> u32 {
    0
}

// --- Static VTables ---

static COMPONENT_VTABLE: IComponentVTable = IComponentVTable {
    base: FUnknownVTable {
        query_interface: comp_query_interface,
        add_ref: comp_add_ref,
        release: comp_release,
    },
    initialize: comp_initialize,
    terminate: comp_terminate,
    get_controller_class_id: comp_get_controller_class_id,
    set_io_mode: comp_set_io_mode,
    get_bus_count: comp_get_bus_count,
    get_bus_info: comp_get_bus_info,
    get_routing_info: comp_get_routing_info,
    activate_bus: comp_activate_bus,
    set_active: comp_set_active,
    set_state: comp_set_state,
    get_state: comp_get_state,
};

static PROCESSOR_VTABLE: IAudioProcessorVTable = IAudioProcessorVTable {
    base: FUnknownVTable {
        query_interface: proc_query_interface,
        add_ref: proc_add_ref,
        release: proc_release,
    },
    set_bus_arrangements: proc_set_bus_arrangements,
    get_bus_arrangement: proc_get_bus_arrangement,
    can_process_sample_size: proc_can_process_sample_size,
    get_latency_samples: proc_get_latency_samples,
    setup_processing: proc_setup_processing,
    set_processing: proc_set_processing,
    process: proc_process,
    get_tail_samples: proc_get_tail_samples,
};

static CONTROLLER_VTABLE: IEditControllerVTable = IEditControllerVTable {
    base: FUnknownVTable {
        query_interface: ctrl_query_interface,
        add_ref: ctrl_add_ref,
        release: ctrl_release,
    },
    initialize: ctrl_initialize,
    terminate: ctrl_terminate,
    set_component_state: ctrl_set_component_state,
    set_state: ctrl_set_state,
    get_state: ctrl_get_state,
    get_parameter_count: ctrl_get_parameter_count,
    get_parameter_info: ctrl_get_parameter_info,
    get_param_string_by_value: ctrl_get_param_string_by_value,
    get_param_value_by_string: ctrl_get_param_value_by_string,
    normalized_param_to_plain: ctrl_normalized_param_to_plain,
    plain_param_to_normalized: ctrl_plain_param_to_normalized,
    get_param_normalized: ctrl_get_param_normalized,
    set_param_normalized: ctrl_set_param_normalized,
    set_component_handler: ctrl_set_component_handler,
    create_view: ctrl_create_view,
};

static CONTEXT_REQ_VTABLE: IProcessContextRequirementsVTable = IProcessContextRequirementsVTable {
    base: FUnknownVTable {
        query_interface: ctx_query_interface,
        add_ref: ctx_add_ref,
        release: ctx_release,
    },
    get_process_context_requirements: ctx_get_process_context_requirements,
};

// ============================================================================
// IPluginFactory3 singleton
// ============================================================================

#[repr(C)]
pub(crate) struct PluginFactory {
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
