# Basic Sampler VST

An 8-pad polyphonic VST3 layered sampler built in Rust with direct VST3 COM bindings, raw OS window wrappers, and a custom Slint hardware UI.

![Sampler UI](screenshot.png)

No JUCE. No Steinberg VST3 C++ SDK. No `nih-plug`. Every COM vtable, RIFF/WAVE decoder, DSP voice engine, and native child-window adapter (Win32, X11, macOS `NSView`) lives in `src/`. The UI uses a custom [Slint](https://slint.dev/) design system rendered into a software pixel buffer via `MinimalSoftwareWindow`, keeping GPU contexts and event loops out of the DAW host process.

## What it does

- **8 layered pads, 32 voices.** Overlap MIDI key zones across pads to stack sounds, or split them across the keyboard. Ships with a built-in "Warm Keys" starter patch on Pad 1.
- **Per-pad shaping.** Brushed-aluminum ADSR and pan rotary knobs, vertical level fader, mute, pitch tracking, one-shot mode, interactive waveform trim handles, draggable ADSR breakpoints, note-range steppers (click or vertical scrub), and draggable key-zone bars.
- **Custom WAV loader.** Drag and drop files onto pads or use the file picker. Decodes mono and stereo PCM (8, 16, 24, 32-bit), IEEE float (32, 64-bit), and `WAVE_FORMAT_EXTENSIBLE`.
- **Live sidechain recording.** Capture up to 60 seconds of incoming sidechain audio onto any pad. Recorded audio saves inside the DAW project state. See [Recording Samples with Sidechain](https://github.com/codenamegary/basic-sampler-vst/wiki/Recording-Samples-with-Sidechain) for setup and use.
- **Tactile Slint hardware UI.** 1020x640 satin-white faceplate with embedded hardware assets, recessed OLED waveform and ADSR displays, and a 4-octave clickable piano (Shift+click sets root note).
- **DAW integration.** 32-bit and 64-bit float audio processing, binary `IBStream` project state persistence, and lock-free UI/audio communication.

![Sampler record-armed pads](screenshot-rec-armed.png)

## Platform support

- **Windows (`x86_64`)**: Full VST3 instrument and native Win32 child window GUI.
- **Linux (`x86_64`)**: Full VST3 instrument and native X11 child window GUI (`X11EmbedWindowID`, VST3 `IRunLoop`, XDND drag-and-drop, and `zenity`/`kdialog` file picker). Loads `libX11.so.6` at runtime (builds need `libfontconfig1-dev` for Slint font discovery).
- **macOS (`arm64` + `x86_64` universal)**: Full VST3 instrument and native `NSView` child view GUI (CoreGraphics blitting, `NSTimer`, `NSOpenPanel` WAV picker, and `NSPasteboardTypeFileURL` drag-and-drop). Ad-hoc signed universal bundle.

## Building and testing

Requires Rust 1.95+ (edition 2024).

Run the unit and VST3 host lifecycle test suite:

```bash
cargo test
```

### Interactive UI preview

Preview the Slint UI in a standalone desktop window without loading a DAW:

```bash
./build-preview.sh
```

Pass `--debug` for faster rebuilds while editing `ui/*.slint` files:

```bash
./build-preview.sh --debug
```

Or run `cargo` directly:

```bash
SLINT_BACKEND=winit-software cargo run --release --bin preview --features preview
```

### Build the Linux VST3 bundle

```bash
./build-linux.sh
```

Packages `dist/Sampler.vst3/Contents/x86_64-linux/Sampler.so` and prints exported VST3 symbols and shared library links. Copy `dist/Sampler.vst3` into `~/.vst3/`.

### Build the Windows VST3 bundle (from Linux / WSL2)

Install the MinGW cross-compiler if missing:

```bash
sudo apt update && sudo apt install -y gcc-mingw-w64-x86-64
```

Then run the build script:

```bash
./build-win.sh
```

Builds `dist/Sampler.vst3/Contents/x86_64-win/Sampler.vst3` for `x86_64-pc-windows-gnu`. Copy `dist/Sampler.vst3` into `C:\Program Files\Common Files\VST3\`.

### Build the macOS VST3 bundle (universal `arm64` + `x86_64`)

Run on macOS:

```bash
./build-macos.sh
```

Joins `aarch64-apple-darwin` and `x86_64-apple-darwin` with `lipo` into `dist/Sampler.vst3/Contents/MacOS/Sampler`, writes `Info.plist` and `PkgInfo`, and ad-hoc signs the bundle. Copy `dist/Sampler.vst3` into `~/Library/Audio/Plug-Ins/VST3/`. For builds downloaded from GitHub Releases, clear Gatekeeper quarantine once:

```bash
xattr -dr com.apple.quarantine ~/Library/Audio/Plug-Ins/VST3/Sampler.vst3
```

## Filesystem layout

```text
.
├── .cargo/
│   └── config.toml          # MinGW linker config for x86_64-pc-windows-gnu
├── Cargo.toml               # Slint software UI deps, preview feature, strict lints
├── build.rs                 # Compiles ui/app.slint with embedded software resources
├── LICENSE                  # MIT license
├── build-linux.sh           # Builds and bundles Linux dist/Sampler.vst3
├── build-macos.sh           # Builds universal macOS dist/Sampler.vst3
├── build-preview.sh         # Builds and runs the standalone Slint UI preview
├── build-win.sh             # Cross-compiles and bundles Windows dist/Sampler.vst3
├── screenshot.png           # Default UI screenshot
├── screenshot-rec-armed.png # Record-armed pad state screenshot
├── ui/
│   ├── app.slint            # Root SamplerWindow, keyboard modifiers, Rust callbacks
│   ├── theme.slint          # Satin-white hardware palette, typography, radii tokens
│   ├── types.slint          # Shared PadData, ZoneBarData, PianoKeyData structs
│   ├── assets/              # Embedded knob filmstrips, fader cap, grain, fonts
│   ├── components/          # Hardware buttons, toggles, knobs, fader, stepper, pad, screen
│   └── sections/            # Top bar, pad bank, inspector, zone lanes, piano keyboard
└── src/
    ├── lib.rs               # VST3 module entry points (GetPluginFactory, InitDll, etc.)
    ├── bridge.rs            # Lock-free note/capture ring buffers and thread-safe state sync
    ├── wav.rs               # RIFF/WAVE decoder and waveform peak generator
    ├── bin/
    │   └── preview.rs       # Standalone interactive Slint preview and screenshot dumper
    ├── sampler/
    │   ├── mod.rs           # 8-pad, 32-voice polyphonic sampler DSP and ADSR engine
    │   ├── starter.rs       # Synthesized "Warm Keys" starter sample
    │   └── state.rs         # Binary project state codec for VST3 IBStream
    ├── ui/
    │   ├── mod.rs           # Slint bindings, state sync, and preview entry points
    │   ├── platform.rs      # Per-thread Slint software Platform and 0x00RRGGBB TargetPixel
    │   ├── plots.rs         # Procedural OLED waveform and ADSR SharedPixelBuffer plots
    │   ├── surface.rs       # Pairs MinimalSoftwareWindow with UiState for OS adapters
    │   └── tests.rs         # Headless Slint rendering, zone drag, and recording tests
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

Pull requests and issues are welcome.

1. **Keep dependencies minimal.** Keep DSP, WAV decoding, VST3 COM bindings, and OS window adapters free of extra crates. Only `slint` and `slint-build` are used for the UI.
2. **Use Conventional Commits.** Run `git config core.hooksPath .githooks` to enable the local `commit-msg` hook.
3. **Document every `unsafe` block.** `Cargo.toml` denies `undocumented_unsafe_blocks` and `unsafe_op_in_unsafe_fn`. Every `unsafe` block needs a clear `// SAFETY:` comment explaining why the invariants hold.
4. **Protect the audio thread.** No allocations, no blocking locks, and no syscalls inside `IAudioProcessor::process`. Pass data across `SharedAudioBridge`.
5. **Verify before opening a PR.** All checks should pass with zero warnings:

```bash
cargo fmt --all -- --check
cargo test
cargo clippy --all-targets -- -D warnings
```

### Good places to jump in

- **DAW compatibility.** Test against more VST3 hosts and report or fix COM ABI quirks.
- **Sampler DSP.** Loop modes, filters, choke groups, or velocity layers.

## License

MIT for this repository's source code. See [LICENSE](LICENSE). Slint is licensed separately under GPLv3, Slint Commercial, or the Slint Royalty-Free Desktop License.
