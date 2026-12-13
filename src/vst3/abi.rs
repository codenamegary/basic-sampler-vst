//! Hand-written 64-bit VST3 COM ABI types, IIDs, and vtables.

use std::ffi::c_void;
use std::mem::{align_of, offset_of, size_of};

pub(crate) type Tuid = [u8; 16];
pub(crate) type TResult = i32;
pub(crate) type TBool = u8;
pub(crate) type String128 = [u16; 128];
pub(crate) type ParamId = u32;
pub(crate) type ParamValue = f64;
pub(crate) type SpeakerArrangement = u64;

cfg_select! {
    target_os = "windows" => {
        pub(crate) const fn inline_uid(l1: u32, l2: u32, l3: u32, l4: u32) -> Tuid {
            [
                (l1 & 0x0000_00FF) as u8,
                ((l1 & 0x0000_FF00) >> 8) as u8,
                ((l1 & 0x00FF_0000) >> 16) as u8,
                ((l1 & 0xFF00_0000) >> 24) as u8,
                ((l2 & 0x00FF_0000) >> 16) as u8,
                ((l2 & 0xFF00_0000) >> 24) as u8,
                (l2 & 0x0000_00FF) as u8,
                ((l2 & 0x0000_FF00) >> 8) as u8,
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

        pub(crate) const K_NO_INTERFACE: TResult = 0x8000_4002_u32.cast_signed();
        pub(crate) const K_INVALID_ARGUMENT: TResult = 0x8007_0057_u32.cast_signed();
        pub(crate) const K_NOT_IMPLEMENTED: TResult = 0x8000_4001_u32.cast_signed();
    }
    _ => {
        pub(crate) const fn inline_uid(l1: u32, l2: u32, l3: u32, l4: u32) -> Tuid {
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

        pub(crate) const K_NO_INTERFACE: TResult = -1;
        pub(crate) const K_INVALID_ARGUMENT: TResult = 2;
        pub(crate) const K_NOT_IMPLEMENTED: TResult = 3;
    }
}

pub(crate) const K_RESULT_OK: TResult = 0;
pub(crate) const K_RESULT_TRUE: TResult = 0;
pub(crate) const K_RESULT_FALSE: TResult = 1;

// Interface IIDs
pub(crate) const IID_FUNKNOWN: Tuid =
    inline_uid(0x0000_0000, 0x0000_0000, 0xC000_0000, 0x0000_0046);
pub(crate) const IID_IPLUGIN_BASE: Tuid =
    inline_uid(0x2288_8DDB, 0x156E_45AE, 0x8358_B348, 0x0819_0625);
pub(crate) const IID_IPLUGIN_FACTORY: Tuid =
    inline_uid(0x7A4D_811C, 0x5211_4A1F, 0xAED9_D2EE, 0x0B43_BF9F);
pub(crate) const IID_IPLUGIN_FACTORY2: Tuid =
    inline_uid(0x0007_B650, 0xF24B_4C0B, 0xA464_EDB9, 0xF00B_2ABB);
pub(crate) const IID_IPLUGIN_FACTORY3: Tuid =
    inline_uid(0x4555_A2AB, 0xC123_4E57, 0x9B12_2910, 0x3687_8931);
pub(crate) const IID_ICOMPONENT: Tuid =
    inline_uid(0xE831_FF31, 0xF2D5_4301, 0x928E_BBEE, 0x2569_7802);
pub(crate) const IID_IAUDIO_PROCESSOR: Tuid =
    inline_uid(0x4204_3F99, 0xB7DA_453C, 0xA569_E79D, 0x9AAE_C33D);
pub(crate) const IID_IEDIT_CONTROLLER: Tuid =
    inline_uid(0xDCD7_BBE3, 0x7742_448D, 0xA874_AACC, 0x979C_759E);
pub(crate) const IID_IPROCESS_CONTEXT_REQUIREMENTS: Tuid =
    inline_uid(0x2A65_4303, 0xEF76_4E3D, 0x95B5_FE83, 0x730E_F6D0);
pub(crate) const IID_IPLUG_VIEW: Tuid =
    inline_uid(0x5BC3_2507, 0xD060_49EA, 0xA615_1B52, 0x2B75_5B29);
#[cfg(target_os = "linux")]
pub(crate) const IID_LINUX_IRUN_LOOP: Tuid =
    inline_uid(0x18C3_5366, 0x9776_4F1A, 0x9C5B_8385, 0x7A87_1389);
#[cfg(target_os = "linux")]
pub(crate) const IID_LINUX_IEVENT_HANDLER: Tuid =
    inline_uid(0x561E_65C9, 0x13A0_496F, 0x813A_2C35, 0x654D_7983);
#[cfg(target_os = "linux")]
pub(crate) const IID_LINUX_ITIMER_HANDLER: Tuid =
    inline_uid(0x10BD_D94F, 0x4142_4774, 0x821F_AD8F, 0xECA7_2CA9);

// Factory & component constants
pub(crate) const K_FACTORY_UNICODE: i32 = 1 << 4;
pub(crate) const K_MANY_INSTANCES: i32 = 0x7FFF_FFFF;
pub(crate) const K_SIMPLE_MODE_SUPPORTED: u32 = 1 << 1;

// Media types
pub(crate) const K_MEDIA_AUDIO: i32 = 0;
pub(crate) const K_MEDIA_EVENT: i32 = 1;

// Bus directions
pub(crate) const K_BUS_INPUT: i32 = 0;
pub(crate) const K_BUS_OUTPUT: i32 = 1;

// Bus types and flags
pub(crate) const K_BUS_MAIN: i32 = 0;
pub(crate) const K_BUS_AUX: i32 = 1;
pub(crate) const K_BUS_DEFAULT_ACTIVE: u32 = 1 << 0;

// Sample sizes
pub(crate) const K_SAMPLE_32: i32 = 0;
pub(crate) const K_SAMPLE_64: i32 = 1;

// Speaker arrangements
pub(crate) const K_SPEAKER_L: SpeakerArrangement = 1 << 0;
pub(crate) const K_SPEAKER_R: SpeakerArrangement = 1 << 1;
pub(crate) const K_ARR_STEREO: SpeakerArrangement = K_SPEAKER_L | K_SPEAKER_R;

// Event types
pub(crate) const K_EVENT_NOTE_ON: u16 = 0;
pub(crate) const K_EVENT_NOTE_OFF: u16 = 1;

// Parameter flags
pub(crate) const K_PARAM_CAN_AUTOMATE: i32 = 1 << 0;

pub(crate) fn copy_ascii<const N: usize>(dst: &mut [u8; N], src: &str) {
    dst.fill(0);
    let bytes = src.as_bytes();
    let len = bytes.len().min(N.saturating_sub(1));
    dst[..len].copy_from_slice(&bytes[..len]);
}

pub(crate) fn copy_utf16<const N: usize>(dst: &mut [u16; N], src: &str) {
    dst.fill(0);
    for (i, unit) in src.encode_utf16().enumerate() {
        if i + 1 >= N {
            break;
        }
        dst[i] = unit;
    }
}

/// Compares a raw 16-byte VST3 UID pointer against a [`Tuid`].
///
/// # Safety
/// If `a` is non-null, it must point to at least 16 readable initialized bytes.
pub(crate) unsafe fn uid_eq(a: *const u8, b: &Tuid) -> bool {
    if a.is_null() {
        return false;
    }
    // SAFETY: Caller guarantees `a` is valid for 16 readable bytes when non-null.
    let slice = unsafe { std::slice::from_raw_parts(a, 16) };
    slice == b
}

// ============================================================================
// Data structures (64-bit natural alignment, matching Steinberg #pragma pack(16))
// ============================================================================

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct PFactoryInfo {
    pub(crate) vendor: [u8; 64],
    pub(crate) url: [u8; 256],
    pub(crate) email: [u8; 128],
    pub(crate) flags: i32,
}

impl Default for PFactoryInfo {
    fn default() -> Self {
        Self {
            vendor: [0; 64],
            url: [0; 256],
            email: [0; 128],
            flags: 0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct PClassInfo {
    pub(crate) cid: Tuid,
    pub(crate) cardinality: i32,
    pub(crate) category: [u8; 32],
    pub(crate) name: [u8; 64],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct PClassInfo2 {
    pub(crate) cid: Tuid,
    pub(crate) cardinality: i32,
    pub(crate) category: [u8; 32],
    pub(crate) name: [u8; 64],
    pub(crate) class_flags: u32,
    pub(crate) sub_categories: [u8; 128],
    pub(crate) vendor: [u8; 64],
    pub(crate) version: [u8; 64],
    pub(crate) sdk_version: [u8; 64],
}

impl Default for PClassInfo2 {
    fn default() -> Self {
        Self {
            cid: [0; 16],
            cardinality: 0,
            category: [0; 32],
            name: [0; 64],
            class_flags: 0,
            sub_categories: [0; 128],
            vendor: [0; 64],
            version: [0; 64],
            sdk_version: [0; 64],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct PClassInfoW {
    pub(crate) cid: Tuid,
    pub(crate) cardinality: i32,
    pub(crate) category: [u8; 32],
    pub(crate) name: [u16; 64],
    pub(crate) class_flags: u32,
    pub(crate) sub_categories: [u8; 128],
    pub(crate) vendor: [u16; 64],
    pub(crate) version: [u16; 64],
    pub(crate) sdk_version: [u16; 64],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct BusInfo {
    pub(crate) media_type: i32,
    pub(crate) direction: i32,
    pub(crate) channel_count: i32,
    pub(crate) name: String128,
    pub(crate) bus_type: i32,
    pub(crate) flags: u32,
}

impl Default for BusInfo {
    fn default() -> Self {
        Self {
            media_type: 0,
            direction: 0,
            channel_count: 0,
            name: [0; 128],
            bus_type: 0,
            flags: 0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct RoutingInfo {
    pub(crate) media_type: i32,
    pub(crate) bus_index: i32,
    pub(crate) channel: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct ProcessSetup {
    pub(crate) process_mode: i32,
    pub(crate) symbolic_sample_size: i32,
    pub(crate) max_samples_per_block: i32,
    pub(crate) sample_rate: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) union AudioChannelBuffers {
    pub(crate) buffers32: *mut *mut f32,
    pub(crate) buffers64: *mut *mut f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct AudioBusBuffers {
    pub(crate) num_channels: i32,
    pub(crate) silence_flags: u64,
    pub(crate) channel_buffers: AudioChannelBuffers,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct ProcessData {
    pub(crate) process_mode: i32,
    pub(crate) symbolic_sample_size: i32,
    pub(crate) num_samples: i32,
    pub(crate) num_inputs: i32,
    pub(crate) num_outputs: i32,
    pub(crate) inputs: *mut AudioBusBuffers,
    pub(crate) outputs: *mut AudioBusBuffers,
    pub(crate) input_parameter_changes: *mut IParameterChanges,
    pub(crate) output_parameter_changes: *mut IParameterChanges,
    pub(crate) input_events: *mut IEventList,
    pub(crate) output_events: *mut IEventList,
    pub(crate) process_context: *mut c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct NoteOnEvent {
    pub(crate) channel: i16,
    pub(crate) pitch: i16,
    pub(crate) tuning: f32,
    pub(crate) velocity: f32,
    pub(crate) length: i32,
    pub(crate) note_id: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct NoteOffEvent {
    pub(crate) channel: i16,
    pub(crate) pitch: i16,
    pub(crate) velocity: f32,
    pub(crate) note_id: i32,
    pub(crate) tuning: f32,
}

/// Union sized and aligned to match Steinberg's `Event` union on 64-bit
/// (`NoteExpressionTextEvent` is 24 bytes with 8-byte alignment).
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) union EventData {
    pub(crate) note_on: NoteOnEvent,
    pub(crate) note_off: NoteOffEvent,
    pub(crate) raw_padding: [u64; 3],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Event {
    pub(crate) bus_index: i32,
    pub(crate) sample_offset: i32,
    pub(crate) ppq_position: f64,
    pub(crate) flags: u16,
    pub(crate) event_type: u16,
    pub(crate) data: EventData,
}

impl Default for Event {
    fn default() -> Self {
        Self {
            bus_index: 0,
            sample_offset: 0,
            ppq_position: 0.0,
            flags: 0,
            event_type: 0,
            data: EventData {
                raw_padding: [0; 3],
            },
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct ParameterInfo {
    pub(crate) id: ParamId,
    pub(crate) title: String128,
    pub(crate) short_title: String128,
    pub(crate) units: String128,
    pub(crate) step_count: i32,
    pub(crate) default_normalized_value: ParamValue,
    pub(crate) unit_id: i32,
    pub(crate) flags: i32,
}

impl Default for ParameterInfo {
    fn default() -> Self {
        Self {
            id: 0,
            title: [0; 128],
            short_title: [0; 128],
            units: [0; 128],
            step_count: 0,
            default_normalized_value: 0.0,
            unit_id: 0,
            flags: 0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct ViewRect {
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) right: i32,
    pub(crate) bottom: i32,
}

// Compile-time ABI layout guards for 64-bit VST3 compliance.
const _: () = {
    assert!(size_of::<PFactoryInfo>() == 452);
    assert!(size_of::<PClassInfo>() == 116);
    assert!(size_of::<PClassInfo2>() == 440);
    assert!(size_of::<PClassInfoW>() == 696);
    assert!(size_of::<BusInfo>() == 276);
    assert!(size_of::<RoutingInfo>() == 12);
    assert!(size_of::<ProcessSetup>() == 24);
    assert!(offset_of!(ProcessSetup, sample_rate) == 16);
    assert!(size_of::<AudioBusBuffers>() == 24);
    assert!(offset_of!(AudioBusBuffers, silence_flags) == 8);
    assert!(offset_of!(AudioBusBuffers, channel_buffers) == 16);
    assert!(size_of::<ProcessData>() == 80);
    assert!(offset_of!(ProcessData, inputs) == 24);
    assert!(offset_of!(ProcessData, input_events) == 56);
    assert!(size_of::<NoteOnEvent>() == 20);
    assert!(size_of::<NoteOffEvent>() == 16);
    assert!(size_of::<EventData>() == 24);
    assert!(align_of::<EventData>() == 8);
    assert!(size_of::<Event>() == 48);
    assert!(offset_of!(Event, data) == 24);
    assert!(size_of::<ParameterInfo>() == 792);
    assert!(offset_of!(ParameterInfo, default_normalized_value) == 776);
    assert!(size_of::<ViewRect>() == 16);
};

// ============================================================================
// COM VTables
// ============================================================================

#[repr(C)]
pub(crate) struct FUnknownVTable {
    pub(crate) query_interface: unsafe extern "system" fn(
        this: *mut c_void,
        iid: *const u8,
        obj: *mut *mut c_void,
    ) -> TResult,
    pub(crate) add_ref: unsafe extern "system" fn(this: *mut c_void) -> u32,
    pub(crate) release: unsafe extern "system" fn(this: *mut c_void) -> u32,
}

#[repr(C)]
pub(crate) struct FUnknown {
    pub(crate) vtable: *const FUnknownVTable,
}

#[repr(C)]
pub(crate) struct IPluginFactory3VTable {
    pub(crate) base: FUnknownVTable,
    pub(crate) get_factory_info:
        unsafe extern "system" fn(this: *mut c_void, info: *mut PFactoryInfo) -> TResult,
    pub(crate) count_classes: unsafe extern "system" fn(this: *mut c_void) -> i32,
    pub(crate) get_class_info:
        unsafe extern "system" fn(this: *mut c_void, index: i32, info: *mut PClassInfo) -> TResult,
    pub(crate) create_instance: unsafe extern "system" fn(
        this: *mut c_void,
        cid: *const u8,
        iid: *const u8,
        obj: *mut *mut c_void,
    ) -> TResult,
    pub(crate) get_class_info2:
        unsafe extern "system" fn(this: *mut c_void, index: i32, info: *mut PClassInfo2) -> TResult,
    pub(crate) get_class_info_unicode:
        unsafe extern "system" fn(this: *mut c_void, index: i32, info: *mut PClassInfoW) -> TResult,
    pub(crate) set_host_context:
        unsafe extern "system" fn(this: *mut c_void, context: *mut c_void) -> TResult,
}

#[repr(C)]
pub(crate) struct IComponentVTable {
    pub(crate) base: FUnknownVTable,
    pub(crate) initialize:
        unsafe extern "system" fn(this: *mut c_void, context: *mut c_void) -> TResult,
    pub(crate) terminate: unsafe extern "system" fn(this: *mut c_void) -> TResult,
    pub(crate) get_controller_class_id:
        unsafe extern "system" fn(this: *mut c_void, class_id: *mut u8) -> TResult,
    pub(crate) set_io_mode: unsafe extern "system" fn(this: *mut c_void, mode: i32) -> TResult,
    pub(crate) get_bus_count:
        unsafe extern "system" fn(this: *mut c_void, media_type: i32, dir: i32) -> i32,
    pub(crate) get_bus_info: unsafe extern "system" fn(
        this: *mut c_void,
        media_type: i32,
        dir: i32,
        index: i32,
        bus: *mut BusInfo,
    ) -> TResult,
    pub(crate) get_routing_info: unsafe extern "system" fn(
        this: *mut c_void,
        in_info: *mut RoutingInfo,
        out_info: *mut RoutingInfo,
    ) -> TResult,
    pub(crate) activate_bus: unsafe extern "system" fn(
        this: *mut c_void,
        media_type: i32,
        dir: i32,
        index: i32,
        state: TBool,
    ) -> TResult,
    pub(crate) set_active: unsafe extern "system" fn(this: *mut c_void, state: TBool) -> TResult,
    pub(crate) set_state:
        unsafe extern "system" fn(this: *mut c_void, state: *mut IBStream) -> TResult,
    pub(crate) get_state:
        unsafe extern "system" fn(this: *mut c_void, state: *mut IBStream) -> TResult,
}

#[repr(C)]
pub(crate) struct IAudioProcessorVTable {
    pub(crate) base: FUnknownVTable,
    pub(crate) set_bus_arrangements: unsafe extern "system" fn(
        this: *mut c_void,
        inputs: *mut SpeakerArrangement,
        num_ins: i32,
        outputs: *mut SpeakerArrangement,
        num_outs: i32,
    ) -> TResult,
    pub(crate) get_bus_arrangement: unsafe extern "system" fn(
        this: *mut c_void,
        dir: i32,
        index: i32,
        arr: *mut SpeakerArrangement,
    ) -> TResult,
    pub(crate) can_process_sample_size:
        unsafe extern "system" fn(this: *mut c_void, symbolic_sample_size: i32) -> TResult,
    pub(crate) get_latency_samples: unsafe extern "system" fn(this: *mut c_void) -> u32,
    pub(crate) setup_processing:
        unsafe extern "system" fn(this: *mut c_void, setup: *mut ProcessSetup) -> TResult,
    pub(crate) set_processing:
        unsafe extern "system" fn(this: *mut c_void, state: TBool) -> TResult,
    pub(crate) process:
        unsafe extern "system" fn(this: *mut c_void, data: *mut ProcessData) -> TResult,
    pub(crate) get_tail_samples: unsafe extern "system" fn(this: *mut c_void) -> u32,
}

#[repr(C)]
pub(crate) struct IEditControllerVTable {
    pub(crate) base: FUnknownVTable,
    pub(crate) initialize:
        unsafe extern "system" fn(this: *mut c_void, context: *mut c_void) -> TResult,
    pub(crate) terminate: unsafe extern "system" fn(this: *mut c_void) -> TResult,
    pub(crate) set_component_state:
        unsafe extern "system" fn(this: *mut c_void, state: *mut IBStream) -> TResult,
    pub(crate) set_state:
        unsafe extern "system" fn(this: *mut c_void, state: *mut IBStream) -> TResult,
    pub(crate) get_state:
        unsafe extern "system" fn(this: *mut c_void, state: *mut IBStream) -> TResult,
    pub(crate) get_parameter_count: unsafe extern "system" fn(this: *mut c_void) -> i32,
    pub(crate) get_parameter_info: unsafe extern "system" fn(
        this: *mut c_void,
        param_index: i32,
        info: *mut ParameterInfo,
    ) -> TResult,
    pub(crate) get_param_string_by_value: unsafe extern "system" fn(
        this: *mut c_void,
        id: ParamId,
        value_normalized: ParamValue,
        string: *mut String128,
    ) -> TResult,
    pub(crate) get_param_value_by_string: unsafe extern "system" fn(
        this: *mut c_void,
        id: ParamId,
        string: *mut u16,
        value_normalized: *mut ParamValue,
    ) -> TResult,
    pub(crate) normalized_param_to_plain: unsafe extern "system" fn(
        this: *mut c_void,
        id: ParamId,
        value_normalized: ParamValue,
    ) -> ParamValue,
    pub(crate) plain_param_to_normalized: unsafe extern "system" fn(
        this: *mut c_void,
        id: ParamId,
        plain_value: ParamValue,
    ) -> ParamValue,
    pub(crate) get_param_normalized:
        unsafe extern "system" fn(this: *mut c_void, id: ParamId) -> ParamValue,
    pub(crate) set_param_normalized:
        unsafe extern "system" fn(this: *mut c_void, id: ParamId, value: ParamValue) -> TResult,
    pub(crate) set_component_handler:
        unsafe extern "system" fn(this: *mut c_void, handler: *mut FUnknown) -> TResult,
    pub(crate) create_view:
        unsafe extern "system" fn(this: *mut c_void, name: *const u8) -> *mut c_void,
}

#[repr(C)]
pub(crate) struct IProcessContextRequirementsVTable {
    pub(crate) base: FUnknownVTable,
    pub(crate) get_process_context_requirements:
        unsafe extern "system" fn(this: *mut c_void) -> u32,
}

#[repr(C)]
pub(crate) struct IPlugViewVTable {
    pub(crate) base: FUnknownVTable,
    pub(crate) is_platform_type_supported:
        unsafe extern "system" fn(this: *mut c_void, platform_type: *const u8) -> TResult,
    pub(crate) attached: unsafe extern "system" fn(
        this: *mut c_void,
        parent: *mut c_void,
        platform_type: *const u8,
    ) -> TResult,
    pub(crate) removed: unsafe extern "system" fn(this: *mut c_void) -> TResult,
    pub(crate) on_wheel: unsafe extern "system" fn(this: *mut c_void, distance: f32) -> TResult,
    pub(crate) on_key_down: unsafe extern "system" fn(
        this: *mut c_void,
        key: u16,
        key_code: i16,
        modifiers: i16,
    ) -> TResult,
    pub(crate) on_key_up: unsafe extern "system" fn(
        this: *mut c_void,
        key: u16,
        key_code: i16,
        modifiers: i16,
    ) -> TResult,
    pub(crate) get_size:
        unsafe extern "system" fn(this: *mut c_void, size: *mut ViewRect) -> TResult,
    pub(crate) on_size:
        unsafe extern "system" fn(this: *mut c_void, new_size: *mut ViewRect) -> TResult,
    pub(crate) on_focus: unsafe extern "system" fn(this: *mut c_void, state: TBool) -> TResult,
    pub(crate) set_frame:
        unsafe extern "system" fn(this: *mut c_void, frame: *mut c_void) -> TResult,
    pub(crate) can_resize: unsafe extern "system" fn(this: *mut c_void) -> TResult,
    pub(crate) check_size_constraint:
        unsafe extern "system" fn(this: *mut c_void, rect: *mut ViewRect) -> TResult,
}

// Host-implemented interfaces called by the plugin

#[repr(C)]
pub(crate) struct IEventListVTable {
    pub(crate) base: FUnknownVTable,
    pub(crate) get_event_count: unsafe extern "system" fn(this: *mut IEventList) -> i32,
    pub(crate) get_event:
        unsafe extern "system" fn(this: *mut IEventList, index: i32, e: *mut Event) -> TResult,
    pub(crate) add_event:
        unsafe extern "system" fn(this: *mut IEventList, e: *mut Event) -> TResult,
}

#[repr(C)]
pub(crate) struct IEventList {
    pub(crate) vtable: *const IEventListVTable,
}

#[repr(C)]
pub(crate) struct IParamValueQueueVTable {
    pub(crate) base: FUnknownVTable,
    pub(crate) get_parameter_id: unsafe extern "system" fn(this: *mut IParamValueQueue) -> ParamId,
    pub(crate) get_point_count: unsafe extern "system" fn(this: *mut IParamValueQueue) -> i32,
    pub(crate) get_point: unsafe extern "system" fn(
        this: *mut IParamValueQueue,
        index: i32,
        sample_offset: *mut i32,
        value: *mut ParamValue,
    ) -> TResult,
    pub(crate) add_point: unsafe extern "system" fn(
        this: *mut IParamValueQueue,
        sample_offset: i32,
        value: ParamValue,
        index: *mut i32,
    ) -> TResult,
}

#[repr(C)]
pub(crate) struct IParamValueQueue {
    pub(crate) vtable: *const IParamValueQueueVTable,
}

#[repr(C)]
pub(crate) struct IParameterChangesVTable {
    pub(crate) base: FUnknownVTable,
    pub(crate) get_parameter_count: unsafe extern "system" fn(this: *mut IParameterChanges) -> i32,
    pub(crate) get_parameter_data: unsafe extern "system" fn(
        this: *mut IParameterChanges,
        index: i32,
    ) -> *mut IParamValueQueue,
    pub(crate) add_parameter_data: unsafe extern "system" fn(
        this: *mut IParameterChanges,
        id: *const ParamId,
        index: *mut i32,
    ) -> *mut IParamValueQueue,
}

#[repr(C)]
pub(crate) struct IParameterChanges {
    pub(crate) vtable: *const IParameterChangesVTable,
}

#[repr(C)]
pub(crate) struct IBStreamVTable {
    pub(crate) base: FUnknownVTable,
    pub(crate) read: unsafe extern "system" fn(
        this: *mut IBStream,
        buffer: *mut c_void,
        num_bytes: i32,
        num_bytes_read: *mut i32,
    ) -> TResult,
    pub(crate) write: unsafe extern "system" fn(
        this: *mut IBStream,
        buffer: *const c_void,
        num_bytes: i32,
        num_bytes_written: *mut i32,
    ) -> TResult,
    pub(crate) seek: unsafe extern "system" fn(
        this: *mut IBStream,
        pos: i64,
        mode: i32,
        result: *mut i64,
    ) -> TResult,
    pub(crate) tell: unsafe extern "system" fn(this: *mut IBStream, pos: *mut i64) -> TResult,
}

#[repr(C)]
pub(crate) struct IBStream {
    pub(crate) vtable: *const IBStreamVTable,
}

#[cfg(target_os = "linux")]
#[repr(C)]
pub(crate) struct LinuxIEventHandlerVTable {
    pub(crate) base: FUnknownVTable,
    pub(crate) on_fd_is_set: unsafe extern "system" fn(this: *mut c_void, fd: i32),
}

#[cfg(target_os = "linux")]
#[repr(C)]
pub(crate) struct LinuxITimerHandlerVTable {
    pub(crate) base: FUnknownVTable,
    pub(crate) on_timer: unsafe extern "system" fn(this: *mut c_void),
}

#[cfg(target_os = "linux")]
#[repr(C)]
pub(crate) struct LinuxIRunLoopVTable {
    pub(crate) base: FUnknownVTable,
    pub(crate) register_event_handler: unsafe extern "system" fn(
        this: *mut LinuxIRunLoop,
        handler: *mut c_void,
        fd: i32,
    ) -> TResult,
    pub(crate) unregister_event_handler:
        unsafe extern "system" fn(this: *mut LinuxIRunLoop, handler: *mut c_void) -> TResult,
    pub(crate) register_timer: unsafe extern "system" fn(
        this: *mut LinuxIRunLoop,
        handler: *mut c_void,
        milliseconds: u64,
    ) -> TResult,
    pub(crate) unregister_timer:
        unsafe extern "system" fn(this: *mut LinuxIRunLoop, handler: *mut c_void) -> TResult,
}

#[cfg(target_os = "linux")]
#[repr(C)]
pub(crate) struct LinuxIRunLoop {
    pub(crate) vtable: *const LinuxIRunLoopVTable,
}
