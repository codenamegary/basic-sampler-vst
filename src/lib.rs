//! Zero-dependency VST3 layered sampler built directly on the VST3 COM ABI and Win32.

#[cfg(any(target_os = "windows", test))]
mod draw;
mod plugin;
mod sampler;
mod ui;
mod view;
mod vst3;
mod wav;
#[cfg(target_os = "windows")]
mod win32;

use std::ffi::c_void;

/// Returns the VST3 `IPluginFactory` singleton pointer for the host.
#[unsafe(no_mangle)]
pub extern "system" fn GetPluginFactory() -> *mut c_void {
    plugin::get_plugin_factory()
}

/// Windows VST3 DLL initialization hook called by hosts on module load.
#[unsafe(no_mangle)]
pub extern "C" fn InitDll() -> bool {
    true
}

/// Windows VST3 DLL teardown hook called by hosts on module unload.
#[unsafe(no_mangle)]
pub extern "C" fn ExitDll() -> bool {
    true
}

/// Linux VST3 module initialization hook.
#[cfg(target_os = "linux")]
#[unsafe(no_mangle)]
pub extern "C" fn ModuleEntry(_shared_library_handle: *mut c_void) -> bool {
    true
}

/// Linux VST3 module teardown hook.
#[cfg(target_os = "linux")]
#[unsafe(no_mangle)]
pub extern "C" fn ModuleExit() -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr;
    use vst3::{
        AudioBusBuffers, AudioChannelBuffers, BusInfo, Event, EventData, FUnknownVTable,
        IAudioProcessorVTable, IComponentVTable, IEditControllerVTable, IEventList,
        IEventListVTable, IID_IAUDIO_PROCESSOR, IID_ICOMPONENT, IID_IEDIT_CONTROLLER,
        IID_IPLUG_VIEW, IID_IPLUGIN_FACTORY3, IPlugViewVTable, IPluginFactory3VTable, K_ARR_STEREO,
        K_BUS_INPUT, K_BUS_OUTPUT, K_EVENT_NOTE_OFF, K_EVENT_NOTE_ON, K_MEDIA_AUDIO, K_MEDIA_EVENT,
        K_NOT_IMPLEMENTED, K_RESULT_OK, K_SAMPLE_32, K_SAMPLE_64, NoteOffEvent, NoteOnEvent,
        PClassInfo2, PFactoryInfo, ParameterInfo, ProcessData, ProcessSetup, ViewRect,
    };

    #[repr(C)]
    struct MockEventList {
        vtable: *const IEventListVTable,
        events: Vec<Event>,
    }

    unsafe extern "system" fn mock_qi(
        _this: *mut c_void,
        _iid: *const u8,
        obj: *mut *mut c_void,
    ) -> i32 {
        // SAFETY: Test caller passes a valid non-null output pointer.
        unsafe { *obj = ptr::null_mut() };
        vst3::K_NO_INTERFACE
    }
    unsafe extern "system" fn mock_add_ref(_this: *mut c_void) -> u32 {
        1
    }
    unsafe extern "system" fn mock_release(_this: *mut c_void) -> u32 {
        1
    }
    unsafe extern "system" fn mock_get_event_count(this: *mut IEventList) -> i32 {
        // SAFETY: `this` points to a live `MockEventList` in this test.
        let list = unsafe { &*(this.cast::<MockEventList>()) };
        i32::try_from(list.events.len()).expect("test event count fits in i32")
    }
    unsafe extern "system" fn mock_get_event(
        this: *mut IEventList,
        index: i32,
        e: *mut Event,
    ) -> i32 {
        // SAFETY: `this` points to a live `MockEventList` in this test.
        let list = unsafe { &*(this.cast::<MockEventList>()) };
        let Ok(idx) = usize::try_from(index) else {
            return vst3::K_INVALID_ARGUMENT;
        };
        if let Some(ev) = list.events.get(idx) {
            // SAFETY: Plugin passes a valid writable `Event` pointer.
            unsafe { *e = *ev };
            K_RESULT_OK
        } else {
            vst3::K_INVALID_ARGUMENT
        }
    }
    unsafe extern "system" fn mock_add_event(_this: *mut IEventList, _e: *mut Event) -> i32 {
        K_NOT_IMPLEMENTED
    }

    static MOCK_EVENT_LIST_VTABLE: IEventListVTable = IEventListVTable {
        base: FUnknownVTable {
            query_interface: mock_qi,
            add_ref: mock_add_ref,
            release: mock_release,
        },
        get_event_count: mock_get_event_count,
        get_event: mock_get_event,
        add_event: mock_add_event,
    };

    #[test]
    fn full_vst3_host_lifecycle_and_midi_sampler_output() {
        assert!(InitDll());

        let factory_ptr = GetPluginFactory();
        assert!(!factory_ptr.is_null());

        // SAFETY: Exercise the COM vtables exposed by `GetPluginFactory` following
        // the exact VST3 host lifecycle contract and releasing every reference.
        unsafe {
            let factory_vt = &*(*(factory_ptr.cast::<*const IPluginFactory3VTable>()));

            let mut f3_ptr: *mut c_void = ptr::null_mut();
            assert_eq!(
                (factory_vt.base.query_interface)(
                    factory_ptr,
                    IID_IPLUGIN_FACTORY3.as_ptr(),
                    &mut f3_ptr,
                ),
                K_RESULT_OK,
            );
            assert_eq!(f3_ptr, factory_ptr);

            let mut finfo = PFactoryInfo::default();
            assert_eq!(
                (factory_vt.get_factory_info)(factory_ptr, &mut finfo),
                K_RESULT_OK
            );
            assert_eq!((factory_vt.count_classes)(factory_ptr), 1);

            let mut cinfo = PClassInfo2::default();
            assert_eq!(
                (factory_vt.get_class_info2)(factory_ptr, 0, &mut cinfo),
                K_RESULT_OK,
            );
            assert_eq!(cinfo.cid, plugin::SAMPLER_CID);

            let mut comp_ptr: *mut c_void = ptr::null_mut();
            assert_eq!(
                (factory_vt.create_instance)(
                    factory_ptr,
                    cinfo.cid.as_ptr(),
                    IID_ICOMPONENT.as_ptr(),
                    &mut comp_ptr,
                ),
                K_RESULT_OK,
            );
            assert!(!comp_ptr.is_null());
            let comp_vt = &*(*(comp_ptr.cast::<*const IComponentVTable>()));

            assert_eq!((comp_vt.initialize)(comp_ptr, ptr::null_mut()), K_RESULT_OK);
            assert_eq!(
                (comp_vt.get_bus_count)(comp_ptr, K_MEDIA_AUDIO, K_BUS_INPUT),
                2
            );
            assert_eq!(
                (comp_vt.get_bus_count)(comp_ptr, K_MEDIA_AUDIO, K_BUS_OUTPUT),
                1
            );
            assert_eq!(
                (comp_vt.get_bus_count)(comp_ptr, K_MEDIA_EVENT, K_BUS_INPUT),
                1
            );

            let mut main_in_info = BusInfo::default();
            assert_eq!(
                (comp_vt.get_bus_info)(comp_ptr, K_MEDIA_AUDIO, K_BUS_INPUT, 0, &mut main_in_info),
                K_RESULT_OK,
            );
            assert_eq!(main_in_info.bus_type, vst3::K_BUS_MAIN);
            assert_eq!(main_in_info.channel_count, 2);

            let mut aux_in_info = BusInfo::default();
            assert_eq!(
                (comp_vt.get_bus_info)(comp_ptr, K_MEDIA_AUDIO, K_BUS_INPUT, 1, &mut aux_in_info),
                K_RESULT_OK,
            );
            assert_eq!(aux_in_info.bus_type, vst3::K_BUS_AUX);
            assert_eq!(aux_in_info.channel_count, 2);

            let mut bus = BusInfo::default();
            assert_eq!(
                (comp_vt.get_bus_info)(comp_ptr, K_MEDIA_AUDIO, K_BUS_OUTPUT, 0, &mut bus),
                K_RESULT_OK,
            );
            assert_eq!(bus.channel_count, 2);

            let mut proc_ptr: *mut c_void = ptr::null_mut();
            assert_eq!(
                (comp_vt.base.query_interface)(
                    comp_ptr,
                    IID_IAUDIO_PROCESSOR.as_ptr(),
                    &mut proc_ptr,
                ),
                K_RESULT_OK,
            );
            let proc_vt = &*(*(proc_ptr.cast::<*const IAudioProcessorVTable>()));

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

            assert_eq!((ctrl_vt.get_parameter_count)(ctrl_ptr), 1);
            let mut pinfo = ParameterInfo::default();
            assert_eq!(
                (ctrl_vt.get_parameter_info)(ctrl_ptr, 0, &mut pinfo),
                K_RESULT_OK
            );
            assert_eq!(
                (ctrl_vt.set_param_normalized)(ctrl_ptr, 0, 1.0),
                K_RESULT_OK
            );

            // Create and inspect IPlugView ("editor")
            let view_ptr = (ctrl_vt.create_view)(ctrl_ptr, c"editor".as_ptr().cast::<u8>());
            assert!(!view_ptr.is_null());
            let view_vt = &*(*(view_ptr.cast::<*const IPlugViewVTable>()));
            let mut queried_view: *mut c_void = ptr::null_mut();
            assert_eq!(
                (view_vt.base.query_interface)(
                    view_ptr,
                    IID_IPLUG_VIEW.as_ptr(),
                    &mut queried_view,
                ),
                K_RESULT_OK,
            );
            let mut rect = ViewRect::default();
            assert_eq!((view_vt.get_size)(view_ptr, &mut rect), K_RESULT_OK);
            assert_eq!(rect.right - rect.left, ui::VIEW_WIDTH);
            assert_eq!(rect.bottom - rect.top, ui::VIEW_HEIGHT);
            assert_eq!((view_vt.base.release)(queried_view), 1);
            assert_eq!((view_vt.base.release)(view_ptr), 0);

            // Setup processing (48 kHz)
            assert_eq!(
                (proc_vt.can_process_sample_size)(proc_ptr, K_SAMPLE_32),
                K_RESULT_OK
            );
            assert_eq!(
                (proc_vt.can_process_sample_size)(proc_ptr, K_SAMPLE_64),
                K_RESULT_OK
            );

            let mut arr = K_ARR_STEREO;
            assert_eq!(
                (proc_vt.set_bus_arrangements)(proc_ptr, ptr::null_mut(), 0, &mut arr, 1),
                K_RESULT_OK,
            );
            let mut setup = ProcessSetup {
                process_mode: 0,
                symbolic_sample_size: K_SAMPLE_32,
                max_samples_per_block: 512,
                sample_rate: 48_000.0,
            };
            assert_eq!(
                (proc_vt.setup_processing)(proc_ptr, &mut setup),
                K_RESULT_OK
            );
            assert_eq!((comp_vt.set_active)(comp_ptr, 1), K_RESULT_OK);
            assert_eq!((proc_vt.set_processing)(proc_ptr, 1), K_RESULT_OK);

            // Process a block with MIDI Note On at C3 (MIDI 48) at sample 10
            let mut left = [0.0_f32; 512];
            let mut right = [0.0_f32; 512];
            let mut ch_ptrs = [left.as_mut_ptr(), right.as_mut_ptr()];
            let mut out_bus = AudioBusBuffers {
                num_channels: 2,
                silence_flags: 0,
                channel_buffers: AudioChannelBuffers {
                    buffers32: ch_ptrs.as_mut_ptr(),
                },
            };

            let mut event_list = MockEventList {
                vtable: &MOCK_EVENT_LIST_VTABLE,
                events: vec![Event {
                    bus_index: 0,
                    sample_offset: 10,
                    ppq_position: 0.0,
                    flags: 1,
                    event_type: K_EVENT_NOTE_ON,
                    data: EventData {
                        note_on: NoteOnEvent {
                            channel: 0,
                            pitch: 48,
                            tuning: 0.0,
                            velocity: 1.0,
                            length: 0,
                            note_id: 42,
                        },
                    },
                }],
            };

            let mut process_data = ProcessData {
                process_mode: 0,
                symbolic_sample_size: K_SAMPLE_32,
                num_samples: 512,
                num_inputs: 0,
                num_outputs: 1,
                inputs: ptr::null_mut(),
                outputs: &mut out_bus,
                input_parameter_changes: ptr::null_mut(),
                output_parameter_changes: ptr::null_mut(),
                input_events: ptr::from_mut(&mut event_list).cast::<IEventList>(),
                output_events: ptr::null_mut(),
                process_context: ptr::null_mut(),
            };

            assert_eq!((proc_vt.process)(proc_ptr, &mut process_data), K_RESULT_OK);

            for i in 0..10 {
                assert_eq!(left[i], 0.0);
                assert_eq!(right[i], 0.0);
            }
            let peak = left[10..].iter().map(|s| s.abs()).fold(0.0_f32, f32::max);
            assert!(peak > 0.1, "expected starter sample audio, got peak {peak}");
            assert_eq!(out_bus.silence_flags, 0);

            // Send Note Off and confirm release returns to silence
            event_list.events = vec![Event {
                bus_index: 0,
                sample_offset: 0,
                ppq_position: 0.0,
                flags: 1,
                event_type: K_EVENT_NOTE_OFF,
                data: EventData {
                    note_off: NoteOffEvent {
                        channel: 0,
                        pitch: 48,
                        velocity: 0.0,
                        note_id: 42,
                        tuning: 0.0,
                    },
                },
            }];
            assert_eq!((proc_vt.process)(proc_ptr, &mut process_data), K_RESULT_OK);

            event_list.events.clear();
            for _ in 0..30 {
                assert_eq!((proc_vt.process)(proc_ptr, &mut process_data), K_RESULT_OK);
            }
            assert!(left.iter().all(|&s| s == 0.0));
            assert_eq!(out_bus.silence_flags, 0b11);

            assert_eq!((proc_vt.set_processing)(proc_ptr, 0), K_RESULT_OK);
            assert_eq!((comp_vt.set_active)(comp_ptr, 0), K_RESULT_OK);
            assert_eq!((comp_vt.terminate)(comp_ptr), K_RESULT_OK);

            assert_eq!((ctrl_vt.base.release)(ctrl_ptr), 2);
            assert_eq!((proc_vt.base.release)(proc_ptr), 1);
            assert_eq!((comp_vt.base.release)(comp_ptr), 0);
            (factory_vt.base.release)(f3_ptr);
            (factory_vt.base.release)(factory_ptr);
        }

        assert!(ExitDll());
    }
}
