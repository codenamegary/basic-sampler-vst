//! Steinberg VST3 `Linux::IRunLoop` COM client and `IEventHandler`/`ITimerHandler` wrappers.

use std::cell::UnsafeCell;
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicU32, Ordering};

use crate::vst3::{
    FUnknown, FUnknownVTable, IID_FUNKNOWN, IID_LINUX_IEVENT_HANDLER, IID_LINUX_IRUN_LOOP,
    IID_LINUX_ITIMER_HANDLER, K_INVALID_ARGUMENT, K_NO_INTERFACE, K_RESULT_OK,
    LinuxIEventHandlerVTable, LinuxIRunLoop, LinuxITimerHandlerVTable, TResult, uid_eq,
};

#[repr(C)]
struct EventHandlerObj {
    vtable: *const LinuxIEventHandlerVTable,
    ref_count: AtomicU32,
    state: UnsafeCell<*mut c_void>,
    callback: fn(*mut c_void, i32),
}

#[repr(C)]
struct TimerHandlerObj {
    vtable: *const LinuxITimerHandlerVTable,
    ref_count: AtomicU32,
    state: UnsafeCell<*mut c_void>,
    callback: fn(*mut c_void),
}

unsafe extern "system" fn event_qi(
    this: *mut c_void,
    iid: *const u8,
    obj: *mut *mut c_void,
) -> TResult {
    if obj.is_null() || iid.is_null() {
        return K_INVALID_ARGUMENT;
    }
    // SAFETY: `iid` is non-null and points to a 16-byte VST3 TUID per COM contract.
    let supported = unsafe { uid_eq(iid, &IID_FUNKNOWN) || uid_eq(iid, &IID_LINUX_IEVENT_HANDLER) };
    if supported {
        // SAFETY: `this` is a live `EventHandlerObj` and `obj` is non-null.
        unsafe {
            event_add_ref(this);
            *obj = this;
        }
        K_RESULT_OK
    } else {
        // SAFETY: `obj` was checked non-null.
        unsafe { *obj = ptr::null_mut() };
        K_NO_INTERFACE
    }
}

unsafe extern "system" fn event_add_ref(this: *mut c_void) -> u32 {
    // SAFETY: `this` is a live `EventHandlerObj` allocated via `Box::into_raw`.
    unsafe {
        (*this.cast::<EventHandlerObj>())
            .ref_count
            .fetch_add(1, Ordering::Relaxed)
            + 1
    }
}

unsafe extern "system" fn event_release(this: *mut c_void) -> u32 {
    let handler = this.cast::<EventHandlerObj>();
    // SAFETY: `handler` is a live `EventHandlerObj` allocated via `Box::into_raw`.
    let prev = unsafe { (*handler).ref_count.fetch_sub(1, Ordering::Release) };
    if prev == 1 {
        std::sync::atomic::fence(Ordering::Acquire);
        // SAFETY: Reference count reached zero and acquire fence grants unique ownership.
        unsafe { drop(Box::from_raw(handler)) };
        0
    } else {
        prev - 1
    }
}

unsafe extern "system" fn event_on_fd_is_set(this: *mut c_void, fd: i32) {
    // SAFETY: `this` is a live `EventHandlerObj` invoked on the host UI thread.
    let handler = unsafe { &*this.cast::<EventHandlerObj>() };
    // SAFETY: `state` is UI-thread-only per VST3 `IPlugView` / `IRunLoop` contract.
    let state = unsafe { *handler.state.get() };
    if !state.is_null() {
        (handler.callback)(state, fd);
    }
}

static EVENT_HANDLER_VTABLE: LinuxIEventHandlerVTable = LinuxIEventHandlerVTable {
    base: FUnknownVTable {
        query_interface: event_qi,
        add_ref: event_add_ref,
        release: event_release,
    },
    on_fd_is_set: event_on_fd_is_set,
};

unsafe extern "system" fn timer_qi(
    this: *mut c_void,
    iid: *const u8,
    obj: *mut *mut c_void,
) -> TResult {
    if obj.is_null() || iid.is_null() {
        return K_INVALID_ARGUMENT;
    }
    // SAFETY: `iid` is non-null and points to a 16-byte VST3 TUID per COM contract.
    let supported = unsafe { uid_eq(iid, &IID_FUNKNOWN) || uid_eq(iid, &IID_LINUX_ITIMER_HANDLER) };
    if supported {
        // SAFETY: `this` is a live `TimerHandlerObj` and `obj` is non-null.
        unsafe {
            timer_add_ref(this);
            *obj = this;
        }
        K_RESULT_OK
    } else {
        // SAFETY: `obj` was checked non-null.
        unsafe { *obj = ptr::null_mut() };
        K_NO_INTERFACE
    }
}

unsafe extern "system" fn timer_add_ref(this: *mut c_void) -> u32 {
    // SAFETY: `this` is a live `TimerHandlerObj` allocated via `Box::into_raw`.
    unsafe {
        (*this.cast::<TimerHandlerObj>())
            .ref_count
            .fetch_add(1, Ordering::Relaxed)
            + 1
    }
}

unsafe extern "system" fn timer_release(this: *mut c_void) -> u32 {
    let handler = this.cast::<TimerHandlerObj>();
    // SAFETY: `handler` is a live `TimerHandlerObj` allocated via `Box::into_raw`.
    let prev = unsafe { (*handler).ref_count.fetch_sub(1, Ordering::Release) };
    if prev == 1 {
        std::sync::atomic::fence(Ordering::Acquire);
        // SAFETY: Reference count reached zero and acquire fence grants unique ownership.
        unsafe { drop(Box::from_raw(handler)) };
        0
    } else {
        prev - 1
    }
}

unsafe extern "system" fn timer_on_timer(this: *mut c_void) {
    // SAFETY: `this` is a live `TimerHandlerObj` invoked on the host UI thread.
    let handler = unsafe { &*this.cast::<TimerHandlerObj>() };
    // SAFETY: `state` is UI-thread-only per VST3 `IPlugView` / `IRunLoop` contract.
    let state = unsafe { *handler.state.get() };
    if !state.is_null() {
        (handler.callback)(state);
    }
}

static TIMER_HANDLER_VTABLE: LinuxITimerHandlerVTable = LinuxITimerHandlerVTable {
    base: FUnknownVTable {
        query_interface: timer_qi,
        add_ref: timer_add_ref,
        release: timer_release,
    },
    on_timer: timer_on_timer,
};

/// Active host `Linux::IRunLoop` event-fd and timer registrations.
pub(super) struct RunLoopRegistration {
    run_loop: *mut LinuxIRunLoop,
    event_handler: *mut EventHandlerObj,
    timer_handler: *mut TimerHandlerObj,
}

impl RunLoopRegistration {
    /// Queries `Linux::IRunLoop` from `frame` and registers the X11 fd and periodic timer.
    ///
    /// # Safety
    /// - If `frame` is non-null, it must be a valid VST3 `IPlugFrame` COM pointer on the UI thread.
    /// - `state` must remain valid until [`Self::detach`] is called.
    pub(super) unsafe fn attach(
        frame: *mut c_void,
        fd: i32,
        interval_ms: u64,
        state: *mut c_void,
        on_fd: fn(*mut c_void, i32),
        on_timer: fn(*mut c_void),
    ) -> Option<Self> {
        if frame.is_null() {
            return None;
        }

        let mut run_loop_raw: *mut c_void = ptr::null_mut();
        // SAFETY: `frame` is a valid COM object inheriting `FUnknown`.
        let qi_res = unsafe {
            let unknown = &*(frame.cast::<FUnknown>());
            ((*unknown.vtable).query_interface)(
                frame,
                IID_LINUX_IRUN_LOOP.as_ptr(),
                &mut run_loop_raw,
            )
        };
        if qi_res != K_RESULT_OK || run_loop_raw.is_null() {
            return None;
        }
        let run_loop = run_loop_raw.cast::<LinuxIRunLoop>();

        let event_handler = Box::into_raw(Box::new(EventHandlerObj {
            vtable: &EVENT_HANDLER_VTABLE,
            ref_count: AtomicU32::new(1),
            state: UnsafeCell::new(state),
            callback: on_fd,
        }));
        let timer_handler = Box::into_raw(Box::new(TimerHandlerObj {
            vtable: &TIMER_HANDLER_VTABLE,
            ref_count: AtomicU32::new(1),
            state: UnsafeCell::new(state),
            callback: on_timer,
        }));

        // SAFETY: `run_loop` was obtained via `query_interface` and both handlers are valid COM objects.
        unsafe {
            let vt = &*(*run_loop).vtable;
            let ev_ok = (vt.register_event_handler)(run_loop, event_handler.cast::<c_void>(), fd);
            let tm_ok = (vt.register_timer)(run_loop, timer_handler.cast::<c_void>(), interval_ms);

            if ev_ok != K_RESULT_OK {
                *(*event_handler).state.get() = ptr::null_mut();
                event_release(event_handler.cast::<c_void>());
            }
            if tm_ok != K_RESULT_OK {
                *(*timer_handler).state.get() = ptr::null_mut();
                timer_release(timer_handler.cast::<c_void>());
            }

            let ev_ptr = if ev_ok == K_RESULT_OK {
                event_handler
            } else {
                ptr::null_mut()
            };
            let tm_ptr = if tm_ok == K_RESULT_OK {
                timer_handler
            } else {
                ptr::null_mut()
            };

            if ev_ptr.is_null() && tm_ptr.is_null() {
                (vt.base.release)(run_loop.cast::<c_void>());
                return None;
            }

            Some(Self {
                run_loop,
                event_handler: ev_ptr,
                timer_handler: tm_ptr,
            })
        }
    }

    /// Detaches state pointers, unregisters both handlers, and releases all COM references.
    pub(super) fn detach(&mut self) {
        if self.run_loop.is_null() {
            return;
        }
        // SAFETY: `self.run_loop` and any non-null handlers were registered in `attach` on the UI thread.
        unsafe {
            let vt = &*(*self.run_loop).vtable;

            if !self.event_handler.is_null() {
                *(*self.event_handler).state.get() = ptr::null_mut();
                (vt.unregister_event_handler)(self.run_loop, self.event_handler.cast::<c_void>());
                event_release(self.event_handler.cast::<c_void>());
                self.event_handler = ptr::null_mut();
            }

            if !self.timer_handler.is_null() {
                *(*self.timer_handler).state.get() = ptr::null_mut();
                (vt.unregister_timer)(self.run_loop, self.timer_handler.cast::<c_void>());
                timer_release(self.timer_handler.cast::<c_void>());
                self.timer_handler = ptr::null_mut();
            }

            (vt.base.release)(self.run_loop.cast::<c_void>());
            self.run_loop = ptr::null_mut();
        }
    }
}

impl Drop for RunLoopRegistration {
    fn drop(&mut self) {
        self.detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vst3::LinuxIRunLoopVTable;

    #[repr(C)]
    struct MockRunLoop {
        vtable: *const LinuxIRunLoopVTable,
        ref_count: AtomicU32,
        event_handler: UnsafeCell<*mut c_void>,
        event_fd: UnsafeCell<i32>,
        timer_handler: UnsafeCell<*mut c_void>,
        timer_interval: UnsafeCell<u64>,
        unregistered_events: AtomicU32,
        unregistered_timers: AtomicU32,
    }

    unsafe extern "system" fn mock_qi(
        this: *mut c_void,
        iid: *const u8,
        obj: *mut *mut c_void,
    ) -> TResult {
        // SAFETY: Test passes valid 16-byte IID and writable output pointer.
        if unsafe { uid_eq(iid, &IID_LINUX_IRUN_LOOP) } {
            // SAFETY: `this` is a live `MockRunLoop` and `obj` is non-null.
            unsafe {
                mock_add_ref(this);
                *obj = this;
            }
            K_RESULT_OK
        } else {
            // SAFETY: `obj` is non-null in test.
            unsafe { *obj = ptr::null_mut() };
            K_NO_INTERFACE
        }
    }

    unsafe extern "system" fn mock_add_ref(this: *mut c_void) -> u32 {
        // SAFETY: `this` points to a live `MockRunLoop` in this test.
        unsafe {
            (*this.cast::<MockRunLoop>())
                .ref_count
                .fetch_add(1, Ordering::Relaxed)
                + 1
        }
    }

    unsafe extern "system" fn mock_release(this: *mut c_void) -> u32 {
        // SAFETY: `this` points to a live `MockRunLoop` in this test.
        unsafe {
            (*this.cast::<MockRunLoop>())
                .ref_count
                .fetch_sub(1, Ordering::Relaxed)
                - 1
        }
    }

    unsafe extern "system" fn mock_reg_event(
        this: *mut LinuxIRunLoop,
        handler: *mut c_void,
        fd: i32,
    ) -> TResult {
        // SAFETY: `this` points to `MockRunLoop` and `handler` is a valid `IEventHandler`.
        unsafe {
            let rl = &*(this.cast::<MockRunLoop>());
            let unk = &*(handler.cast::<FUnknown>());
            ((*unk.vtable).add_ref)(handler);
            *rl.event_handler.get() = handler;
            *rl.event_fd.get() = fd;
        }
        K_RESULT_OK
    }

    unsafe extern "system" fn mock_unreg_event(
        this: *mut LinuxIRunLoop,
        handler: *mut c_void,
    ) -> TResult {
        // SAFETY: `this` points to `MockRunLoop` and `handler` was registered above.
        unsafe {
            let rl = &*(this.cast::<MockRunLoop>());
            rl.unregistered_events.fetch_add(1, Ordering::Relaxed);
            *rl.event_handler.get() = ptr::null_mut();
            let unk = &*(handler.cast::<FUnknown>());
            ((*unk.vtable).release)(handler);
        }
        K_RESULT_OK
    }

    unsafe extern "system" fn mock_reg_timer(
        this: *mut LinuxIRunLoop,
        handler: *mut c_void,
        milliseconds: u64,
    ) -> TResult {
        // SAFETY: `this` points to `MockRunLoop` and `handler` is a valid `ITimerHandler`.
        unsafe {
            let rl = &*(this.cast::<MockRunLoop>());
            let unk = &*(handler.cast::<FUnknown>());
            ((*unk.vtable).add_ref)(handler);
            *rl.timer_handler.get() = handler;
            *rl.timer_interval.get() = milliseconds;
        }
        K_RESULT_OK
    }

    unsafe extern "system" fn mock_unreg_timer(
        this: *mut LinuxIRunLoop,
        handler: *mut c_void,
    ) -> TResult {
        // SAFETY: `this` points to `MockRunLoop` and `handler` was registered above.
        unsafe {
            let rl = &*(this.cast::<MockRunLoop>());
            rl.unregistered_timers.fetch_add(1, Ordering::Relaxed);
            *rl.timer_handler.get() = ptr::null_mut();
            let unk = &*(handler.cast::<FUnknown>());
            ((*unk.vtable).release)(handler);
        }
        K_RESULT_OK
    }

    static MOCK_RUN_LOOP_VTABLE: LinuxIRunLoopVTable = LinuxIRunLoopVTable {
        base: FUnknownVTable {
            query_interface: mock_qi,
            add_ref: mock_add_ref,
            release: mock_release,
        },
        register_event_handler: mock_reg_event,
        unregister_event_handler: mock_unreg_event,
        register_timer: mock_reg_timer,
        unregister_timer: mock_unreg_timer,
    };

    struct CallbackCounts {
        last_fd: i32,
        fd_calls: u32,
        timer_calls: u32,
    }

    fn on_fd_cb(state: *mut c_void, fd: i32) {
        // SAFETY: Test passes a pointer to `CallbackCounts` valid until `detach`.
        let counts = unsafe { &mut *state.cast::<CallbackCounts>() };
        counts.last_fd = fd;
        counts.fd_calls += 1;
    }

    fn on_timer_cb(state: *mut c_void) {
        // SAFETY: Test passes a pointer to `CallbackCounts` valid until `detach`.
        let counts = unsafe { &mut *state.cast::<CallbackCounts>() };
        counts.timer_calls += 1;
    }

    #[test]
    fn registers_dispatches_and_unregisters_host_run_loop_handlers() {
        let mut mock = MockRunLoop {
            vtable: &MOCK_RUN_LOOP_VTABLE,
            ref_count: AtomicU32::new(1),
            event_handler: UnsafeCell::new(ptr::null_mut()),
            event_fd: UnsafeCell::new(-1),
            timer_handler: UnsafeCell::new(ptr::null_mut()),
            timer_interval: UnsafeCell::new(0),
            unregistered_events: AtomicU32::new(0),
            unregistered_timers: AtomicU32::new(0),
        };
        let mut counts = CallbackCounts {
            last_fd: -1,
            fd_calls: 0,
            timer_calls: 0,
        };

        // SAFETY: `mock` and `counts` remain pinned on the stack until `reg` is dropped.
        let mut reg = unsafe {
            RunLoopRegistration::attach(
                ptr::from_mut(&mut mock).cast::<c_void>(),
                17,
                40,
                ptr::from_mut(&mut counts).cast::<c_void>(),
                on_fd_cb,
                on_timer_cb,
            )
            .expect("run loop registration should succeed")
        };

        assert_eq!(mock.ref_count.load(Ordering::Relaxed), 2);
        // SAFETY: Reading mock fields initialized by `attach`.
        unsafe {
            assert_eq!(*mock.event_fd.get(), 17);
            assert_eq!(*mock.timer_interval.get(), 40);

            let ev_ptr = *mock.event_handler.get();
            assert!(!ev_ptr.is_null());
            let ev_vt = &*(*(ev_ptr.cast::<*const LinuxIEventHandlerVTable>()));
            let mut queried = ptr::null_mut();
            assert_eq!(
                (ev_vt.base.query_interface)(
                    ev_ptr,
                    IID_LINUX_IEVENT_HANDLER.as_ptr(),
                    &mut queried
                ),
                K_RESULT_OK
            );
            assert_eq!(queried, ev_ptr);
            (ev_vt.base.release)(queried);
            (ev_vt.on_fd_is_set)(ev_ptr, 17);

            let tm_ptr = *mock.timer_handler.get();
            assert!(!tm_ptr.is_null());
            let tm_vt = &*(*(tm_ptr.cast::<*const LinuxITimerHandlerVTable>()));
            let mut queried_tm = ptr::null_mut();
            assert_eq!(
                (tm_vt.base.query_interface)(
                    tm_ptr,
                    IID_LINUX_ITIMER_HANDLER.as_ptr(),
                    &mut queried_tm
                ),
                K_RESULT_OK
            );
            assert_eq!(queried_tm, tm_ptr);
            (tm_vt.base.release)(queried_tm);
            (tm_vt.on_timer)(tm_ptr);
        }

        assert_eq!(counts.last_fd, 17);
        assert_eq!(counts.fd_calls, 1);
        assert_eq!(counts.timer_calls, 1);

        reg.detach();
        assert_eq!(mock.unregistered_events.load(Ordering::Relaxed), 1);
        assert_eq!(mock.unregistered_timers.load(Ordering::Relaxed), 1);
        assert_eq!(mock.ref_count.load(Ordering::Relaxed), 1);
    }
}
