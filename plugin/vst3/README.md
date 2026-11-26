# GENESIS instrument

Load Genesis as a stereo instrument and play notes on MIDI channel 1. The phase-modulation and ring-modulation organisms receive the same notes. Raise **Coupling** to feed each organism's output back into its partner's synthesis. **Blend** sets the balance at the stereo output. **Output** sets the master level, with unity at 75%. Switch topology while holding a chord to hear the ring organism adopt the PM excitation branch. The editor's A4 shapes are reference renders of the graphs.

## Build

Use a 64-bit Rust 1.85.1 toolchain, Cargo, CMake 3.25 or later and a C++ compiler. Use Visual Studio 2022 with the Desktop development with C++ workload and the Windows MSVC Rust toolchain for the native Windows build. Linux builds need the SDK's X11/XCB, Cairo/Pango, GTKmm and other development headers. Build from the repository root.

```sh
git clone --branch v3.8.1_build_84 --depth 1 --recurse-submodules --shallow-submodules https://github.com/steinbergmedia/vst3sdk.git ../vst3sdk
cmake -S plugin/vst3 -B build/instrument -DGENESIS_VST3_SDK:PATH=../vst3sdk -DCMAKE_BUILD_TYPE=Release
cmake --build build/instrument --config Release --target Genesis genesis-host-test --parallel
```

On Windows, configure from a Developer PowerShell using `-G "Visual Studio 17 2022" -A x64`. The SDK produces the entire `Genesis.vst3` bundle under `build/instrument/VST3/Release` and runs its validator after linking. To test locally, load the whole bundle from a VST3 folder scanned by the host. To remove a manual installation, remove that bundle. A native Windows build and an Ableton project session are separate verification steps.

The `genesis-host-test` executable takes the absolute path to the built bundle and a new WAV path. It loads the module using the SDK hosting API, saves a state, reopens it in fresh instances, performs sample-offset automation, compares parent and offspring, and renders a musical performance. Build trees differ in where they place the executable. The PCM file is stereo at 48 kHz.

To package a bundle with the dependency notices, run the following from the repository root. Use a new output path for each package.

```sh
python3 scripts/package-instrument.py build/instrument/VST3/Release/Genesis.vst3 ../vst3sdk artifacts/Genesis.zip
```

Pass `--soak` after the WAV path to time 30 minutes of uninterrupted 8-note output. This runs the SDK real-time processing mode in memory. It exercises 675,000 blocks at 48 kHz and 128 samples per block. It does not measure a sound device's underrun counter.

To regress the native Linux editor startup path, configure with `-DSMTG_ENABLE_VST3_HOSTING_EXAMPLES=ON` and build the SDK `editorhost` target. On a private X11 display with a window manager, run `python3 plugin/vst3/tests/editor-smoke.py /path/to/editorhost /path/to/Genesis.vst3 /new/path/editor.png`. The check waits for the embedded window to paint before saving the screenshot.
