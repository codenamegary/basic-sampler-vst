//! Preset domain model, sans-I/O binary serialization, and user preset library storage.

use std::fmt;
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::{NUM_PADS, PadConfig, PadState, create_default_drumkit_pads, encode_state};

pub(crate) const DEFAULT_PRESET_NAME: &str = "Default Drumkit";

const PRESET_MAGIC: &[u8; 4] = b"SMPR";
const PRESET_VERSION_V1: u32 = 1;
const PRESET_EXTENSION: &str = "smpr";
const MAX_PRESET_NAME_CHARS: usize = 32;
const MAX_PRESET_PAYLOAD_BYTES: usize = 64 * 1024 * 1024;
const FLOAT_EPSILON: f32 = 1e-4;

/// Domain error for preset validation, protection, serialization, and disk storage.
#[derive(Debug)]
pub(crate) enum PresetError {
    EmptyName,
    FactoryReadOnly,
    DuplicateName,
    NotFound,
    InvalidFormat,
    Io(io::Error),
}

impl fmt::Display for PresetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyName => write!(f, "Preset name cannot be empty"),
            Self::FactoryReadOnly => {
                write!(f, "Default preset is read-only. Use Save As.")
            }
            Self::DuplicateName => write!(f, "Preset name already exists"),
            Self::NotFound => write!(f, "Preset not found"),
            Self::InvalidFormat => write!(f, "Invalid preset file format"),
            Self::Io(err) => write!(f, "Preset storage error: {err}"),
        }
    }
}

impl std::error::Error for PresetError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            Self::EmptyName
            | Self::FactoryReadOnly
            | Self::DuplicateName
            | Self::NotFound
            | Self::InvalidFormat => None,
        }
    }
}

impl From<io::Error> for PresetError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

/// Validated, trimmed, control-free preset name capped to [`MAX_PRESET_NAME_CHARS`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PresetName(String);

impl PresetName {
    /// Parses and sanitizes a raw preset name at the system boundary.
    pub(crate) fn parse(raw: &str) -> Result<Self, PresetError> {
        let cleaned: String = raw
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_PRESET_NAME_CHARS)
            .collect();
        let trimmed = cleaned.trim();
        if trimmed.is_empty() {
            return Err(PresetError::EmptyName);
        }
        if trimmed.len() == cleaned.len() {
            Ok(Self(cleaned))
        } else {
            Ok(Self(trimmed.to_owned()))
        }
    }

    #[must_use]
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }

    #[must_use]
    pub(crate) fn eq_ignore_case(&self, other: &str) -> bool {
        self.0.eq_ignore_ascii_case(other)
    }
}

impl AsRef<str> for PresetName {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PresetName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Distinguishes the built-in read-only factory kit from user-managed presets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PresetKind {
    Factory,
    User,
}

/// Lightweight preset metadata exposed to the UI list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PresetSummary {
    pub(crate) name: String,
    pub(crate) kind: PresetKind,
}

impl PresetSummary {
    #[must_use]
    pub(crate) const fn is_factory(&self) -> bool {
        matches!(self.kind, PresetKind::Factory)
    }
}

/// Mutually exclusive backing storage for a preset entry.
enum PresetSource {
    Factory,
    User {
        file_path: Option<PathBuf>,
        state_bytes: Vec<u8>,
    },
}

struct PresetEntry {
    name: PresetName,
    source: PresetSource,
}

impl PresetEntry {
    const fn kind(&self) -> PresetKind {
        match self.source {
            PresetSource::Factory => PresetKind::Factory,
            PresetSource::User { .. } => PresetKind::User,
        }
    }

    const fn is_factory(&self) -> bool {
        matches!(self.source, PresetSource::Factory)
    }
}

/// Decoded payload of a preset to load into the sampler bridge.
pub(crate) enum LoadedPreset {
    FactoryDefault {
        name: String,
        pads: Box<[PadState; NUM_PADS]>,
    },
    UserState {
        name: String,
        state_bytes: Vec<u8>,
    },
}

/// Manages the built-in read-only factory preset and persistent user presets.
pub(crate) struct PresetLibrary {
    storage_dir: Option<PathBuf>,
    entries: Vec<PresetEntry>,
    active_index: usize,
}

impl PresetLibrary {
    /// Opens a preset library backed by `storage_dir` (or purely in-memory when `None`).
    #[must_use]
    pub(crate) fn open(storage_dir: Option<PathBuf>) -> Self {
        let factory = PresetEntry {
            name: PresetName(String::from(DEFAULT_PRESET_NAME)),
            source: PresetSource::Factory,
        };
        let mut entries = vec![factory];

        if let Some(ref dir) = storage_dir {
            let mut user_entries = load_user_presets_from_dir(dir);
            user_entries.sort_by(|a, b| {
                a.name
                    .as_str()
                    .to_ascii_lowercase()
                    .cmp(&b.name.as_str().to_ascii_lowercase())
            });
            for entry in user_entries {
                if !entries
                    .iter()
                    .any(|e| e.name.eq_ignore_case(entry.name.as_str()))
                {
                    entries.push(entry);
                }
            }
        }

        Self {
            storage_dir,
            entries,
            active_index: 0,
        }
    }

    #[must_use]
    pub(crate) fn summaries(&self) -> Vec<PresetSummary> {
        self.entries
            .iter()
            .map(|e| PresetSummary {
                name: e.name.as_str().to_owned(),
                kind: e.kind(),
            })
            .collect()
    }

    #[must_use]
    pub(crate) const fn active_index(&self) -> usize {
        self.active_index
    }

    #[must_use]
    pub(crate) fn active_name(&self) -> &str {
        self.entries[self.active_index].name.as_str()
    }

    #[must_use]
    pub(crate) fn is_active_factory(&self) -> bool {
        self.entries[self.active_index].is_factory()
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    /// Selects an active preset by name without changing pad buffers (used on VST3 state restore).
    pub(crate) fn set_active_by_name(&mut self, name: &str) -> bool {
        if let Some(idx) = self
            .entries
            .iter()
            .position(|e| e.name.eq_ignore_case(name))
        {
            self.active_index = idx;
            true
        } else {
            self.active_index = 0;
            false
        }
    }

    /// Returns the loaded payload for the currently active preset.
    #[must_use]
    pub(crate) fn active_payload(&self) -> LoadedPreset {
        self.payload_at(self.active_index)
    }

    /// Selects a preset by index and returns its loadable state.
    pub(crate) fn select(&mut self, idx: usize) -> Result<LoadedPreset, PresetError> {
        if idx >= self.entries.len() {
            return Err(PresetError::NotFound);
        }
        self.active_index = idx;
        Ok(self.payload_at(idx))
    }

    /// Steps relative to the active preset with wrap-around and returns its loadable state.
    pub(crate) fn step(&mut self, delta: i32) -> Result<LoadedPreset, PresetError> {
        let len = i32::try_from(self.entries.len()).map_err(|_| PresetError::NotFound)?;
        if len == 0 {
            return Err(PresetError::NotFound);
        }
        let cur = i32::try_from(self.active_index).map_err(|_| PresetError::NotFound)?;
        let next =
            usize::try_from((cur + delta).rem_euclid(len)).map_err(|_| PresetError::NotFound)?;
        self.select(next)
    }

    /// Overwrites the active user preset; blocked on the factory preset.
    pub(crate) fn save_active(
        &mut self,
        master_gain: f64,
        pads: &[PadState; NUM_PADS],
    ) -> Result<String, PresetError> {
        if self.is_active_factory() {
            return Err(PresetError::FactoryReadOnly);
        }
        let state_bytes = encode_state(master_gain, pads);
        let idx = self.active_index;
        let name = self.entries[idx].name.clone();
        let file_path = self.write_user_preset_file(&name, &state_bytes, idx)?;

        self.entries[idx].source = PresetSource::User {
            file_path,
            state_bytes,
        };
        Ok(name.as_str().to_owned())
    }

    /// Saves the current pad state under a new (or existing user) preset name.
    pub(crate) fn save_as(
        &mut self,
        raw_name: &str,
        master_gain: f64,
        pads: &[PadState; NUM_PADS],
    ) -> Result<String, PresetError> {
        let name = PresetName::parse(raw_name)?;
        if let Some(existing_idx) = self
            .entries
            .iter()
            .position(|e| e.name.eq_ignore_case(name.as_str()))
        {
            if self.entries[existing_idx].is_factory() {
                return Err(PresetError::FactoryReadOnly);
            }
            let state_bytes = encode_state(master_gain, pads);
            let file_path = self.write_user_preset_file(&name, &state_bytes, existing_idx)?;
            self.entries[existing_idx].name = name.clone();
            self.entries[existing_idx].source = PresetSource::User {
                file_path,
                state_bytes,
            };
            self.active_index = existing_idx;
            return Ok(name.as_str().to_owned());
        }

        let state_bytes = encode_state(master_gain, pads);
        let file_path = if let Some(ref dir) = self.storage_dir {
            let path = preset_file_path(dir, &name);
            write_preset_file_atomic(&path, &name, &state_bytes)?;
            Some(path)
        } else {
            None
        };

        self.entries.push(PresetEntry {
            name: name.clone(),
            source: PresetSource::User {
                file_path,
                state_bytes,
            },
        });
        self.sort_user_entries_preserving_active(name.as_str());
        Ok(name.as_str().to_owned())
    }

    /// Renames a user preset in memory and on disk; blocked on the factory preset.
    pub(crate) fn rename(&mut self, idx: usize, raw_name: &str) -> Result<String, PresetError> {
        let Some(entry) = self.entries.get(idx) else {
            return Err(PresetError::NotFound);
        };
        if entry.is_factory() {
            return Err(PresetError::FactoryReadOnly);
        }
        let new_name = PresetName::parse(raw_name)?;
        let collides = self
            .entries
            .iter()
            .enumerate()
            .any(|(i, e)| i != idx && e.name.eq_ignore_case(new_name.as_str()));
        if collides {
            return Err(PresetError::DuplicateName);
        }

        let active_name = self.active_name().to_owned();
        let renaming_active = idx == self.active_index;

        let (old_path, state_bytes) = match &self.entries[idx].source {
            PresetSource::Factory => return Err(PresetError::FactoryReadOnly),
            PresetSource::User {
                file_path,
                state_bytes,
            } => (file_path.clone(), state_bytes.clone()),
        };

        let new_path = if let Some(ref dir) = self.storage_dir {
            let target = preset_file_path(dir, &new_name);
            write_preset_file_atomic(&target, &new_name, &state_bytes)?;
            if let Some(ref prev) = old_path
                && prev != &target
            {
                let _ = fs::remove_file(prev);
            }
            Some(target)
        } else {
            None
        };

        self.entries[idx].name = new_name.clone();
        self.entries[idx].source = PresetSource::User {
            file_path: new_path,
            state_bytes,
        };

        let target_active = if renaming_active {
            new_name.as_str().to_owned()
        } else {
            active_name
        };
        self.sort_user_entries_preserving_active(&target_active);
        Ok(new_name.as_str().to_owned())
    }

    /// Deletes a user preset from memory and disk; falls back to the factory kit if active.
    pub(crate) fn delete(
        &mut self,
        idx: usize,
    ) -> Result<(String, Option<LoadedPreset>), PresetError> {
        let Some(entry) = self.entries.get(idx) else {
            return Err(PresetError::NotFound);
        };
        if entry.is_factory() {
            return Err(PresetError::FactoryReadOnly);
        }

        if let PresetSource::User {
            file_path: Some(ref path),
            ..
        } = entry.source
        {
            match fs::remove_file(path) {
                Ok(()) => {}
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => return Err(PresetError::Io(err)),
            }
        }

        let removed = self.entries.remove(idx);
        let fallback = if self.active_index == idx {
            self.active_index = 0;
            Some(self.payload_at(0))
        } else {
            if idx < self.active_index {
                self.active_index -= 1;
            }
            None
        };
        Ok((removed.name.as_str().to_owned(), fallback))
    }

    /// Suggests a non-colliding copy name for the active preset to pre-fill Save As.
    #[must_use]
    pub(crate) fn default_copy_name(&self) -> String {
        let base = format!("{} Copy", self.active_name());
        if !self.entries.iter().any(|e| e.name.eq_ignore_case(&base)) {
            return base;
        }
        for n in 2..=99 {
            let candidate = format!("{base} {n}");
            if !self
                .entries
                .iter()
                .any(|e| e.name.eq_ignore_case(&candidate))
            {
                return candidate;
            }
        }
        base
    }

    fn payload_at(&self, idx: usize) -> LoadedPreset {
        let entry = &self.entries[idx];
        match &entry.source {
            PresetSource::Factory => LoadedPreset::FactoryDefault {
                name: entry.name.as_str().to_owned(),
                pads: Box::new(create_default_drumkit_pads()),
            },
            PresetSource::User { state_bytes, .. } => LoadedPreset::UserState {
                name: entry.name.as_str().to_owned(),
                state_bytes: state_bytes.clone(),
            },
        }
    }

    fn write_user_preset_file(
        &self,
        name: &PresetName,
        state_bytes: &[u8],
        existing_idx: usize,
    ) -> Result<Option<PathBuf>, PresetError> {
        let Some(ref dir) = self.storage_dir else {
            return Ok(None);
        };
        let path = match &self.entries[existing_idx].source {
            PresetSource::User {
                file_path: Some(existing),
                ..
            } => existing.clone(),
            PresetSource::User {
                file_path: None, ..
            }
            | PresetSource::Factory => preset_file_path(dir, name),
        };
        write_preset_file_atomic(&path, name, state_bytes)?;
        Ok(Some(path))
    }

    fn sort_user_entries_preserving_active(&mut self, active_name: &str) {
        if self.entries.len() > 2 {
            self.entries[1..].sort_by(|a, b| {
                a.name
                    .as_str()
                    .to_ascii_lowercase()
                    .cmp(&b.name.as_str().to_ascii_lowercase())
            });
        }
        self.active_index = self
            .entries
            .iter()
            .position(|e| e.name.eq_ignore_case(active_name))
            .unwrap_or(0);
    }
}

/// Resolves the platform-standard per-user directory for saved sampler presets.
#[must_use]
pub(crate) fn default_preset_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("Sampler").join("Presets"))
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME").map(|p| {
            PathBuf::from(p)
                .join("Library")
                .join("Application Support")
                .join("Sampler")
                .join("Presets")
        })
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME")
            && !xdg.is_empty()
        {
            return Some(PathBuf::from(xdg).join("sampler").join("presets"));
        }
        std::env::var_os("HOME").map(|p| {
            PathBuf::from(p)
                .join(".local")
                .join("share")
                .join("sampler")
                .join("presets")
        })
    }
}

/// Sans-I/O binary encoder for `.smpr` preset files (`SMPR` v1).
pub(crate) fn encode_preset_to(
    mut writer: impl Write,
    name: &PresetName,
    state_bytes: &[u8],
) -> Result<(), PresetError> {
    let name_bytes = name.as_str().as_bytes();
    let name_len = u32::try_from(name_bytes.len()).map_err(|_| PresetError::InvalidFormat)?;
    let state_len = u32::try_from(state_bytes.len()).map_err(|_| PresetError::InvalidFormat)?;

    writer.write_all(PRESET_MAGIC)?;
    writer.write_all(&PRESET_VERSION_V1.to_le_bytes())?;
    writer.write_all(&name_len.to_le_bytes())?;
    writer.write_all(name_bytes)?;
    writer.write_all(&state_len.to_le_bytes())?;
    writer.write_all(state_bytes)?;
    writer.flush()?;
    Ok(())
}

/// Sans-I/O binary decoder for `.smpr` preset files (`SMPR` v1).
pub(crate) fn decode_preset_from(
    mut reader: impl Read,
) -> Result<(PresetName, Vec<u8>), PresetError> {
    let mut header = [0_u8; 8];
    reader
        .read_exact(&mut header)
        .map_err(|_| PresetError::InvalidFormat)?;
    if &header[0..4] != PRESET_MAGIC {
        return Err(PresetError::InvalidFormat);
    }
    let version = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
    if version != PRESET_VERSION_V1 {
        return Err(PresetError::InvalidFormat);
    }

    let mut len_buf = [0_u8; 4];
    reader
        .read_exact(&mut len_buf)
        .map_err(|_| PresetError::InvalidFormat)?;
    let name_len =
        usize::try_from(u32::from_le_bytes(len_buf)).map_err(|_| PresetError::InvalidFormat)?;
    if name_len == 0 || name_len > MAX_PRESET_NAME_CHARS * 4 {
        return Err(PresetError::InvalidFormat);
    }
    let mut name_raw = vec![0_u8; name_len];
    reader
        .read_exact(&mut name_raw)
        .map_err(|_| PresetError::InvalidFormat)?;
    let name_str = String::from_utf8(name_raw).map_err(|_| PresetError::InvalidFormat)?;
    let name = PresetName::parse(&name_str).map_err(|_| PresetError::InvalidFormat)?;

    reader
        .read_exact(&mut len_buf)
        .map_err(|_| PresetError::InvalidFormat)?;
    let state_len =
        usize::try_from(u32::from_le_bytes(len_buf)).map_err(|_| PresetError::InvalidFormat)?;
    if state_len == 0 || state_len > MAX_PRESET_PAYLOAD_BYTES {
        return Err(PresetError::InvalidFormat);
    }
    let mut state_bytes = vec![0_u8; state_len];
    reader
        .read_exact(&mut state_bytes)
        .map_err(|_| PresetError::InvalidFormat)?;

    Ok((name, state_bytes))
}

/// Compares current pads against a saved preset baseline using float tolerances.
#[must_use]
pub(crate) fn pads_match_baseline(
    current: &[PadState; NUM_PADS],
    baseline: &[PadState; NUM_PADS],
) -> bool {
    current.iter().zip(baseline.iter()).all(|(a, b)| {
        a.name == b.name
            && a.file_path == b.file_path
            && a.is_recorded == b.is_recorded
            && a.built_in == b.built_in
            && pad_config_approx_eq(&a.config, &b.config)
            && buffers_match(&a.buffer, &b.buffer)
    })
}

fn pad_config_approx_eq(a: &PadConfig, b: &PadConfig) -> bool {
    a.low_note == b.low_note
        && a.high_note == b.high_note
        && a.root_note == b.root_note
        && a.pitch_track == b.pitch_track
        && a.one_shot == b.one_shot
        && a.muted == b.muted
        && approx_eq_f32(a.gain, b.gain)
        && approx_eq_f32(a.pan, b.pan)
        && approx_eq_f32(a.trim_start, b.trim_start)
        && approx_eq_f32(a.trim_end, b.trim_end)
        && approx_eq_f32(a.attack_ms, b.attack_ms)
        && approx_eq_f32(a.decay_ms, b.decay_ms)
        && approx_eq_f32(a.sustain, b.sustain)
        && approx_eq_f32(a.release_ms, b.release_ms)
}

#[inline]
fn approx_eq_f32(a: f32, b: f32) -> bool {
    (a - b).abs() <= FLOAT_EPSILON
}

fn buffers_match(
    a: &Option<Arc<crate::wav::SampleBuffer>>,
    b: &Option<Arc<crate::wav::SampleBuffer>>,
) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(ba), Some(bb)) => {
            Arc::ptr_eq(ba, bb)
                || (ba.sample_rate == bb.sample_rate
                    && ba.len() == bb.len()
                    && ba.left.first() == bb.left.first()
                    && ba.right.last() == bb.right.last())
        }
        (Some(_), None) | (None, Some(_)) => false,
    }
}

fn load_user_presets_from_dir(dir: &Path) -> Vec<PresetEntry> {
    let Ok(read_dir) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut loaded = Vec::new();
    for entry in read_dir.flatten() {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some(PRESET_EXTENSION) {
            continue;
        }
        let Ok(file) = File::open(&path) else {
            continue;
        };
        let reader = BufReader::new(file);
        if let Ok((name, state_bytes)) = decode_preset_from(reader) {
            loaded.push(PresetEntry {
                name,
                source: PresetSource::User {
                    file_path: Some(path),
                    state_bytes,
                },
            });
        }
    }
    loaded
}

fn write_preset_file_atomic(
    path: &Path,
    name: &PresetName,
    state_bytes: &[u8],
) -> Result<(), PresetError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_path = path.with_extension("smpr.tmp");
    let write_result = (|| -> Result<(), PresetError> {
        let file = File::create(&tmp_path)?;
        let writer = BufWriter::new(file);
        encode_preset_to(writer, name, state_bytes)
    })();
    if let Err(err) = write_result {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(PresetError::Io(err));
    }
    Ok(())
}

fn preset_file_path(dir: &Path, name: &PresetName) -> PathBuf {
    let slug: String = name
        .as_str()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let trimmed_slug = slug.trim_matches('-');
    let prefix = if trimmed_slug.is_empty() {
        "preset"
    } else {
        trimmed_slug
    };
    let hash = fnv1a_32(name.as_str().to_ascii_lowercase().as_bytes());
    dir.join(format!("{prefix}-{hash:08x}.{PRESET_EXTENSION}"))
}

const fn fnv1a_32(bytes: &[u8]) -> u32 {
    let mut hash: u32 = 0x811C_9DC5;
    let mut i = 0;
    while i < bytes.len() {
        hash ^= bytes[i] as u32;
        hash = hash.wrapping_mul(0x0100_0193);
        i += 1;
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    /// RAII temporary directory fixture that cleans up automatically on drop.
    struct TempPresetDir(PathBuf);

    impl TempPresetDir {
        fn new() -> Self {
            let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let pid = std::process::id();
            let path = std::env::temp_dir().join(format!("sampler-preset-test-{pid}-{seq}"));
            fs::create_dir_all(&path).expect("create temp preset dir");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempPresetDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn preset_name_parses_trims_sanitizes_and_rejects_empty() {
        assert!(matches!(
            PresetName::parse("   \t\n "),
            Err(PresetError::EmptyName)
        ));
        let parsed = PresetName::parse("  Funk\tKit\n ").expect("valid name");
        assert_eq!(parsed.as_str(), "FunkKit");
    }

    #[test]
    fn sans_io_codec_round_trips_preset_bytes() {
        let name = PresetName::parse("808 Punch").expect("valid name");
        let payload = vec![1_u8, 2, 3, 4, 5, 6];
        let mut buf = Vec::new();
        encode_preset_to(&mut buf, &name, &payload).expect("encode");

        let (decoded_name, decoded_payload) = decode_preset_from(&buf[..]).expect("decode");
        assert_eq!(decoded_name, name);
        assert_eq!(decoded_payload, payload);

        assert!(matches!(
            decode_preset_from(&b"NOPE"[..]),
            Err(PresetError::InvalidFormat)
        ));
    }

    #[test]
    fn factory_preset_is_protected_from_save_rename_and_delete() {
        let mut lib = PresetLibrary::open(None);
        let pads = create_default_drumkit_pads();

        assert_eq!(lib.active_name(), DEFAULT_PRESET_NAME);
        assert!(lib.is_active_factory());
        assert_eq!(lib.len(), 1);

        assert!(matches!(
            lib.save_active(0.8, &pads),
            Err(PresetError::FactoryReadOnly)
        ));
        assert!(matches!(
            lib.save_as("default drumkit", 0.8, &pads),
            Err(PresetError::FactoryReadOnly)
        ));
        assert!(matches!(
            lib.rename(0, "My Kit"),
            Err(PresetError::FactoryReadOnly)
        ));
        assert!(matches!(lib.delete(0), Err(PresetError::FactoryReadOnly)));
    }

    #[test]
    fn user_presets_persist_reload_rename_and_delete_on_disk() {
        let dir = TempPresetDir::new();
        let mut pads = create_default_drumkit_pads();
        pads[0].name = String::from("Heavy Kick");
        pads[0].config.gain = 0.6;

        // Create and persist two user presets.
        let mut lib = PresetLibrary::open(Some(dir.path().to_path_buf()));
        let saved_name = lib
            .save_as("Boom Bap", 0.8, &pads)
            .expect("save user preset");
        assert_eq!(saved_name, "Boom Bap");
        assert!(!lib.is_active_factory());

        pads[1].config.pan = -0.5;
        assert_eq!(lib.save_active(0.8, &pads).expect("overwrite"), "Boom Bap");

        lib.save_as("Ambient Kit", 0.75, &pads)
            .expect("save second user preset");
        assert_eq!(lib.len(), 3);

        // Reopen from disk and confirm sorting (Factory first, then alphabetical user presets).
        let mut reopened = PresetLibrary::open(Some(dir.path().to_path_buf()));
        let names: Vec<String> = reopened.summaries().into_iter().map(|s| s.name).collect();
        assert_eq!(names, vec!["Default Drumkit", "Ambient Kit", "Boom Bap"]);

        // Rename user preset and verify disk survives reload.
        reopened
            .rename(2, "Dusty Drums")
            .expect("rename user preset");
        let after_rename = PresetLibrary::open(Some(dir.path().to_path_buf()));
        let names: Vec<String> = after_rename
            .summaries()
            .into_iter()
            .map(|s| s.name)
            .collect();
        assert_eq!(names, vec!["Default Drumkit", "Ambient Kit", "Dusty Drums"]);

        // Delete active user preset -> falls back to factory kit and removes file from disk.
        let mut for_delete = PresetLibrary::open(Some(dir.path().to_path_buf()));
        for_delete.select(1).expect("select Ambient Kit");
        let (removed, fallback) = for_delete.delete(1).expect("delete active");
        assert_eq!(removed, "Ambient Kit");
        assert!(fallback.is_some());
        assert_eq!(for_delete.active_index(), 0);

        let after_delete = PresetLibrary::open(Some(dir.path().to_path_buf()));
        let names: Vec<String> = after_delete
            .summaries()
            .into_iter()
            .map(|s| s.name)
            .collect();
        assert_eq!(names, vec!["Default Drumkit", "Dusty Drums"]);
    }

    #[test]
    fn baseline_comparison_uses_float_tolerance_and_detects_edits() {
        let base = create_default_drumkit_pads();
        let mut copy = base.clone();
        assert!(pads_match_baseline(&copy, &base));

        // Tiny sub-epsilon float drift still matches.
        copy[0].config.gain += 1e-6;
        assert!(pads_match_baseline(&copy, &base));

        // Real parameter edit flips baseline comparison to modified.
        copy[0].config.gain = 0.4;
        assert!(!pads_match_baseline(&copy, &base));
    }
}
