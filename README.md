# Basic Sampler VST

An 8-pad polyphonic VST3 layered sampler built in pure Rust with zero dependencies.

Look at `Cargo.toml`. The `[dependencies]` table is empty.

No JUCE. No Steinberg VST3 C++ SDK. No `nih-plug`. No GUI toolkit. No tracing or logging framework. No `windows-sys`. No `x11rb`. No `objc2`. Not even a WAV crate. Every COM vtable, RIFF/WAVE parser, 2D software renderer, 5x7 bitmap font, Win32 binding, X11 binding, and macOS AppKit/CoreGraphics binding lives right here in `src/`.

The release `.vst3` binary weighs under 1 MB per architecture on Windows, Linux, and macOS, links only standard OS libraries, and compiles from scratch in under a second.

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
- **Linux (`x86_64`)**: Full VST3 instrument and native X11 child window GUI (`X11EmbedWindowID`, VST3 `IRunLoop`, XDND drag-and-drop, and `zenity`/`kdialog` file picker). Loads `libX11.so.6` at runtime so builds need no `-dev` packages.
- **macOS (`arm64` + `x86_64` universal)**: Full VST3 instrument and native `NSView` child view GUI (CoreGraphics blitting, `NSTimer`, `NSOpenPanel` WAV picker, and `NSPasteboardTypeFileURL` drag-and-drop). Ad-hoc signed universal bundle.

## Building and testing

Requires Rust 1.95+ (edition 2024).

Run the unit and VST3 host lifecycle test suite:

```bash
cargo test
```

### Build the Linux VST3 bundle

Run the Linux build script:

```bash
./build-linux.sh
```

This builds the release shared library, packages it into `dist/Sampler.vst3/Contents/x86_64-linux/Sampler.so`, and prints the exported VST3 symbols and library dependencies.

To use it in a Linux DAW, copy `dist/Sampler.vst3` into `~/.vst3/`.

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

### Build the macOS VST3 bundle (universal `arm64` + `x86_64`)

Run the macOS build script on macOS:

```bash
./build-macos.sh
```

This builds `aarch64-apple-darwin` and `x86_64-apple-darwin`, joins them with `lipo` into `dist/Sampler.vst3/Contents/MacOS/Sampler`, writes `Info.plist` and `PkgInfo`, and ad-hoc signs the bundle.

To use it in a macOS DAW, copy `dist/Sampler.vst3` into `~/Library/Audio/Plug-Ins/VST3/`. For builds downloaded from GitHub Releases, clear Gatekeeper quarantine once:

```bash
xattr -dr com.apple.quarantine ~/Library/Audio/Plug-Ins/VST3/Sampler.vst3
```

## Filesystem layout

```text
.
├── .cargo/
│   └── config.toml          # MinGW linker config for x86_64-pc-windows-gnu
├── Cargo.toml               # Empty [dependencies] and strict clippy/unsafe lints
├── LICENSE                  # MIT license
├── build-linux.sh           # Builds and bundles Linux dist/Sampler.vst3
├── build-macos.sh           # Builds universal macOS dist/Sampler.vst3
├── build-win.sh             # Cross-compiles and bundles Windows dist/Sampler.vst3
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
        ├── stub.rs          # Fallback backend for unsupported targets
        ├── macos/
        │   ├── mod.rs       # macOS NSView child view host, timer, file picker, drag-and-drop
        │   ├── ffi.rs       # Raw 64-bit Objective-C, AppKit, and CoreGraphics FFI bindings
        │   └── protocol.rs  # Pure modifier, coordinate, bitmap sizing, and file URL helpers
        ├── win32/
        │   ├── mod.rs       # Win32 child window host, timers, file dialog, drag-and-drop
        │   └── ffi.rs       # Raw 64-bit Win32 structs, constants, and FFI declarations
        └── x11/
            ├── mod.rs       # X11 child window host, XDND drag-and-drop, file picker
            ├── ffi.rs       # Raw 64-bit Xlib structs, layout guards, and dlopen loader
            ├── protocol.rs  # Visual pixel packing, XDND URI decoding, dialog output parsing
            └── runloop.rs   # VST3 Linux IRunLoop event-fd and timer COM handlers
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
