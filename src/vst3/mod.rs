//! Hand-written VST3 COM ABI definitions and plugin/factory/view implementations.

mod abi;
mod component;
mod controller;
mod factory;
mod plugin;
mod processor;
mod view;

#[cfg(test)]
mod tests;

pub(crate) use factory::get_plugin_factory;

#[cfg(all(target_os = "linux", test))]
pub(crate) use abi::LinuxIRunLoopVTable;
#[cfg(target_os = "linux")]
pub(crate) use abi::{
    FUnknown, FUnknownVTable, IID_FUNKNOWN, IID_LINUX_IEVENT_HANDLER, IID_LINUX_IRUN_LOOP,
    IID_LINUX_ITIMER_HANDLER, K_INVALID_ARGUMENT, K_NO_INTERFACE, K_RESULT_OK,
    LinuxIEventHandlerVTable, LinuxIRunLoop, LinuxITimerHandlerVTable, TResult, uid_eq,
};
