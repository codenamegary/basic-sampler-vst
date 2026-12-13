# Basic Sampler VST

An 8-pad polyphonic VST3 layered sampler built in pure Rust with zero dependencies.

Look at `Cargo.toml`. The `[dependencies]` table is empty.

No JUCE. No Steinberg VST3 C++ SDK. No `nih-plug`. No GUI toolkit. No tracing or logging framework. No `windows-sys`. Not even a WAV crate. Every COM vtable, RIFF/WAVE parser, 2D software renderer, 5x7 bitmap font, and Win32 FFI binding lives right here in `src/`.

The release Windows `.vst3` binary weighs under 1 MB, links only standard Windows DLLs, and compiles from scratch in under a second.

## Why zero dependencies?

Audio plugin builds usually start with gigabytes of C++ SDKs, CMake files, framework macros, and hundreds of transitive crates.

This repo takes the opposite bet. Talk directly to the VST3 COM ABI. Draw pixels directly into a 32-bit framebuffer. Push audio and MIDI across lock-free ring buffers. Keep the whole plugin small enough to read in an afternoon.

## What it does

- **8 layered pads, 32 voices.** Overlap MIDI key zones across pads to stack sounds, or split them across the keyboard. Ships with a built-in "Warm Keys" starter patch on Pad 1.
- **Per-pad shaping.** Level fader, stereo pan, mute, pitch tracking, one-shot mode, waveform trim handles, ADSR envelope, and draggable key zones (low, high, root).
- **Zero-dep WAV loader.** Drag and drop files onto pads or use the file picker. Decodes mono and stereo PCM (8, 16, 24, 32-bit), IEEE float (32, 64-bit), and `WAVE_FORMAT_EXTENSIBLE`.
- **Live sidechain recording.** Hold to record incoming audio directly onto any pad (up to 60 seconds). Recorded audio saves right inside the DAW project state.
- **Software-rendered UI.** 1020x640 dark chassis with waveform overviews, interactive ADSR curves, pad controls, and a 4-octave clickable piano.
- **DAW integration.** 32-bit and 64-bit float audio processing, binary `IBStream` project state persistence, and lock-free UI/audio communication.

## Platform support

- **Windows (`x86_64`)**: Full VST3 instrument and native Win32 child window GUI.
- **Linux and macOS**: Core DSP, WAV decoder, software UI, and VST3 entry points (`ModuleEntry`, `bundleEntry`) compile and pass tests. Native window backends (`X11EmbedWindowID` + `IRunLoop` on Linux, `NSView` on macOS) currently use a stub in `src/platform/stub.rs`.

## Building and testing

Requires Rust 1.95+ (edition 2024).

Run the unit and VST3 host lifecycle test suite:

```bash
cargo test
```

### Build the Windows VST3 bundle (from Linux / WSL2)

Install the MinGW cross-compiler if missing:

```bash
sudo apt update && sudo apt install -y gcc-mingw-w64-x86-64
```

Then run the build script:

```bash
./build-win.sh
```

This adds the `x86_64-pc-windows-gnu` target if needed, compiles the release DLL, packages it into `dist/Sampler.vst3/Contents/x86_64-win/Sampler.vst3`, and prints the exported VST3 symbols and DLL imports.

To use it in a Windows DAW, copy `dist/Sampler.vst3` into `C:\Program Files\Common Files\VST3\`.

## Filesystem layout

```text
.
├── .cargo/
│   └── config.toml          # MinGW linker config for x86_64-pc-windows-gnu
├── Cargo.toml               # Empty [dependencies] and strict clippy/unsafe lints
├── LICENSE                  # MIT license
├── build-win.sh             # Cross-compiles and bundles dist/Sampler.vst3
└── src/
    ├── lib.rs               # VST3 module entry points (GetPluginFactory, InitDll, etc.)
    ├── bridge.rs            # Lock-free note/capture ring buffers and thread-safe state sync
    ├── wav.rs               # RIFF/WAVE decoder and waveform peak generator
    ├── draw.rs              # 2D software framebuffer, primitives, and embedded 5x7 font
    ├── sampler/
    │   ├── mod.rs           # 8-pad, 32-voice polyphonic sampler DSP and ADSR engine
    │   ├── starter.rs       # Synthesized "Warm Keys" starter sample
    │   └── state.rs         # Binary project state codec for VST3 IBStream
    ├── ui/
    │   ├── mod.rs           # Platform-independent UI state, palette, and drag targets
    │   ├── layout.rs        # Geometry, hit-testing, and coordinate math
    │   ├── input.rs         # Pointer, drag, timer, sidechain record, and file-drop logic
    │   ├── render.rs        # Software rendering for pads, waveform, ADSR, zones, and piano
    │   ├── surface.rs       # Pairs SamplerUi with a Framebuffer and dirty tracking
    │   └── tests.rs         # Headless UI interaction and recording tests
    ├── vst3/
    │   ├── mod.rs           # VST3 module root
    │   ├── abi.rs           # Hand-written 64-bit VST3 COM types, IIDs, and vtables
    │   ├── factory.rs       # IPluginFactory3 singleton and plugin metadata
    │   ├── plugin.rs        # Single-component SamplerPlugin and FUnknown dispatch
    │   ├── component.rs     # IPluginBase / IComponent lifecycle, buses, and IBStream I/O
    │   ├── controller.rs    # IEditController and IProcessContextRequirements
    │   ├── processor.rs     # IAudioProcessor (f32/f64 rendering and sidechain capture)
    │   ├── view.rs          # OS-agnostic IPlugView wrapper over NativeWindow
    │   └── tests.rs         # End-to-end VST3 COM lifecycle and MIDI audio tests
    └── platform/
        ├── mod.rs           # Compile-time OS window backend selection
        ├── stub.rs          # Placeholder backend for Linux and macOS
        └── win32/
            ├── mod.rs       # Win32 child window host, timers, file dialog, drag-and-drop
            └── ffi.rs       # Raw 64-bit Win32 structs, constants, and FFI declarations
```

## Contributing

Pull requests and issues are welcome. Keep the spirit of the repo intact:

1. **Zero external dependencies.** Everything stays pure Rust `std` plus raw OS FFI where needed. Do not add crates to `Cargo.toml`.
2. **Use Conventional Commits.** Run `git config core.hooksPath .githooks` to enable the local `commit-msg` hook.
3. **Document every `unsafe` block.** `Cargo.toml` denies `undocumented_unsafe_blocks` and `unsafe_op_in_unsafe_fn`. Every `unsafe` block needs a clear `// SAFETY:` comment explaining why the invariants hold.
4. **Protect the audio thread.** No allocations, no blocking locks, and no syscalls inside `IAudioProcessor::process`. Pass data across `SharedAudioBridge`.
5. **Verify before opening a PR.** Both commands should pass with zero warnings:

```bash
cargo test
cargo clippy --all-targets
```

### Good places to jump in

- **DAW compatibility.** Test against more VST3 hosts and report or fix COM ABI quirks.
- **Sampler DSP.** Loop modes, filters, choke groups, or velocity layers.

## License

MIT. See [LICENSE](LICENSE).
