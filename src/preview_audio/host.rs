//! Stateful controller coordinating preview output, sidechain routing, and device lists.

use std::sync::Arc;

use super::backend::{
    AudioBackend, AudioDeviceInfo, DEFAULT_PREVIEW_SAMPLE_RATE, RunningStream,
    format_sample_rate_khz,
};
use super::dsp::start_test_synth_stream;
use crate::bridge::SharedAudioBridge;

/// UI-ready row describing a selectable output or sidechain input option.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AudioMenuOption {
    pub(crate) name: String,
    pub(crate) detail: String,
    pub(crate) active: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum OutputSelection {
    Off,
    Default,
    Device(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum SidechainSelection {
    Off,
    TestSynth,
    Default,
    Device(String),
}

/// Coordinates standalone preview audio output, sidechain input, and device selection state.
pub(crate) struct PreviewAudioHost<B: AudioBackend> {
    bridge: Arc<SharedAudioBridge>,
    backend: B,
    outputs: Vec<AudioDeviceInfo>,
    inputs: Vec<AudioDeviceInfo>,
    output_selection: OutputSelection,
    sidechain_selection: SidechainSelection,
    output_stream: Option<RunningStream>,
    input_stream: Option<RunningStream>,
    last_error: Option<String>,
}

impl<B: AudioBackend> PreviewAudioHost<B> {
    #[must_use]
    pub(crate) fn new(bridge: Arc<SharedAudioBridge>, backend: B) -> Self {
        let outputs = backend.list_outputs();
        let inputs = backend.list_inputs();
        bridge.set_diag_input_active(1, false);
        Self {
            bridge,
            backend,
            outputs,
            inputs,
            output_selection: OutputSelection::Off,
            sidechain_selection: SidechainSelection::Off,
            output_stream: None,
            input_stream: None,
            last_error: None,
        }
    }

    pub(crate) fn start_default_output(&mut self) {
        self.apply_output_selection(OutputSelection::Default);
    }

    pub(crate) fn select_output_index(&mut self, idx: usize) {
        let selection = match idx {
            0 => OutputSelection::Off,
            1 => OutputSelection::Default,
            n => match self.outputs.get(n - 2) {
                Some(dev) => OutputSelection::Device(dev.id.clone()),
                None => return,
            },
        };
        self.apply_output_selection(selection);
    }

    pub(crate) fn select_input_index(&mut self, idx: usize) {
        let selection = match idx {
            0 => SidechainSelection::Off,
            1 => SidechainSelection::TestSynth,
            2 => SidechainSelection::Default,
            n => match self.inputs.get(n - 3) {
                Some(dev) => SidechainSelection::Device(dev.id.clone()),
                None => return,
            },
        };
        self.apply_input_selection(selection);
    }

    pub(crate) fn refresh_devices(&mut self) {
        self.outputs = self.backend.list_outputs();
        self.inputs = self.backend.list_inputs();
        if let OutputSelection::Device(ref id) = self.output_selection
            && !self.outputs.iter().any(|d| &d.id == id)
        {
            self.output_stream = None;
            self.output_selection = OutputSelection::Off;
        }
        if let SidechainSelection::Device(ref id) = self.sidechain_selection
            && !self.inputs.iter().any(|d| &d.id == id)
        {
            self.input_stream = None;
            self.sidechain_selection = SidechainSelection::Off;
            self.bridge.set_diag_input_active(1, false);
        }
        self.sync_bridge_sample_rate();
    }

    #[must_use]
    pub(crate) fn output_options(&self) -> Vec<AudioMenuOption> {
        let mut items = Vec::with_capacity(self.outputs.len() + 2);
        items.push(AudioMenuOption {
            name: String::from("Off (Mute)"),
            detail: String::new(),
            active: self.output_selection == OutputSelection::Off,
        });
        items.push(AudioMenuOption {
            name: String::from("System Default"),
            detail: String::from("OS"),
            active: self.output_selection == OutputSelection::Default,
        });
        for dev in &self.outputs {
            let active =
                matches!(&self.output_selection, OutputSelection::Device(id) if id == &dev.id);
            items.push(AudioMenuOption {
                name: dev.name.clone(),
                detail: dev.detail.clone(),
                active,
            });
        }
        items
    }

    #[must_use]
    pub(crate) fn input_options(&self) -> Vec<AudioMenuOption> {
        let mut items = Vec::with_capacity(self.inputs.len() + 3);
        items.push(AudioMenuOption {
            name: String::from("Off"),
            detail: String::new(),
            active: self.sidechain_selection == SidechainSelection::Off,
        });
        items.push(AudioMenuOption {
            name: String::from("Test Synth"),
            detail: String::from("Built-in"),
            active: self.sidechain_selection == SidechainSelection::TestSynth,
        });
        items.push(AudioMenuOption {
            name: String::from("System Default"),
            detail: String::from("OS"),
            active: self.sidechain_selection == SidechainSelection::Default,
        });
        for dev in &self.inputs {
            let active = matches!(&self.sidechain_selection, SidechainSelection::Device(id) if id == &dev.id);
            items.push(AudioMenuOption {
                name: dev.name.clone(),
                detail: dev.detail.clone(),
                active,
            });
        }
        items
    }

    #[must_use]
    pub(crate) fn is_output_active(&self) -> bool {
        self.output_stream.is_some()
    }

    #[must_use]
    pub(crate) fn is_sidechain_active(&self) -> bool {
        self.input_stream.is_some()
    }

    #[must_use]
    pub(crate) fn status_text(&self) -> String {
        if let Some(ref err) = self.last_error {
            return err.clone();
        }
        let out_name = match &self.output_selection {
            OutputSelection::Off => "Muted",
            OutputSelection::Default => "Default Out",
            OutputSelection::Device(id) => self
                .outputs
                .iter()
                .find(|d| &d.id == id)
                .map_or(id.as_str(), |d| d.name.as_str()),
        };
        let sc_name = match &self.sidechain_selection {
            SidechainSelection::Off => "Off",
            SidechainSelection::TestSynth => "Test Synth",
            SidechainSelection::Default => "Default In",
            SidechainSelection::Device(id) => self
                .inputs
                .iter()
                .find(|d| &d.id == id)
                .map_or(id.as_str(), |d| d.name.as_str()),
        };
        format!("{out_name} · SC: {sc_name}")
    }

    #[must_use]
    pub(crate) fn sample_rate_label(&self) -> String {
        let Some(sr) = self
            .output_stream
            .as_ref()
            .map(|s| s.sample_rate_hz)
            .or_else(|| self.input_stream.as_ref().map(|s| s.sample_rate_hz))
        else {
            return String::from("Muted");
        };
        format_sample_rate_khz(sr)
    }

    fn apply_output_selection(&mut self, selection: OutputSelection) {
        self.output_stream = None;
        self.last_error = None;
        let device_id = match &selection {
            OutputSelection::Off => {
                self.output_selection = OutputSelection::Off;
                self.sync_bridge_sample_rate();
                return;
            }
            OutputSelection::Default => None,
            OutputSelection::Device(id) => Some(id.as_str()),
        };

        match self
            .backend
            .start_output(device_id, Arc::clone(&self.bridge))
        {
            Ok(stream) => {
                self.output_stream = Some(stream);
                self.output_selection = selection;
            }
            Err(err) => {
                self.output_selection = OutputSelection::Off;
                self.last_error = Some(err.to_string());
            }
        }
        self.sync_bridge_sample_rate();
    }

    fn apply_input_selection(&mut self, selection: SidechainSelection) {
        self.input_stream = None;
        self.last_error = None;
        let result = match &selection {
            SidechainSelection::Off => {
                self.sidechain_selection = SidechainSelection::Off;
                self.bridge.set_diag_input_active(1, false);
                self.bridge.update_input_peak(0.0);
                self.sync_bridge_sample_rate();
                return;
            }
            SidechainSelection::TestSynth => start_test_synth_stream(Arc::clone(&self.bridge)),
            SidechainSelection::Default => self.backend.start_input(None, Arc::clone(&self.bridge)),
            SidechainSelection::Device(id) => self
                .backend
                .start_input(Some(id.as_str()), Arc::clone(&self.bridge)),
        };

        match result {
            Ok(stream) => {
                self.input_stream = Some(stream);
                self.sidechain_selection = selection;
                self.bridge.set_diag_input_active(1, true);
            }
            Err(err) => {
                self.sidechain_selection = SidechainSelection::Off;
                self.bridge.set_diag_input_active(1, false);
                self.bridge.update_input_peak(0.0);
                self.last_error = Some(err.to_string());
            }
        }
        self.sync_bridge_sample_rate();
    }

    fn sync_bridge_sample_rate(&self) {
        let sr = self
            .input_stream
            .as_ref()
            .map(|s| s.sample_rate_hz)
            .or_else(|| self.output_stream.as_ref().map(|s| s.sample_rate_hz))
            .unwrap_or(DEFAULT_PREVIEW_SAMPLE_RATE);
        self.bridge.set_sample_rate(f64::from(sr));
    }
}
