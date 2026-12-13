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
