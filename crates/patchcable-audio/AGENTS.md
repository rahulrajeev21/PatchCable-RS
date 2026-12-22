# patchcable-audio

Real audio for each operating system. macOS and Linux are done, Windows is not. Read the root `AGENTS.md` first.

Check your work from any system. The first command type-checks the macOS code without a Mac:

```sh
rustup target add aarch64-apple-darwin
cargo clippy -p patchcable-audio --all-targets --target aarch64-apple-darwin -- -D warnings
cargo test -p patchcable-audio
```

On a Mac, also run `scripts/macos-app.sh trial`, then open the app that it builds. It plays a quiet tone and prints a report:

```sh
open -W --stdout /tmp/trial.txt "target/macos/PatchCable Trial.app"
```

On Linux, also run `scripts/linux-trial.sh`. It starts its own copy of PipeWire and listens to what each output plays.

## Files

| File in `src` | What it does |
| :--- | :--- |
| `macos/mod.rs` | `CoreAudioBackend`, which implements `AudioBackend` and sends requests to a worker thread |
| `macos/system.rs` | Runs on the worker thread: lists devices and apps, opens streams |
| `macos/tap.rs` | Captures and silences an app |
| `macos/stream.rs` | Runs a callback on a device's audio thread |
| `macos/processes.rs` | Lists processes that use audio, and groups helpers under their app |
| `macos/property.rs` | Reads and writes Core Audio properties |
| `linux/mod.rs` | `PipeWireBackend`, which implements `AudioBackend` and sends requests to a worker thread |
| `linux/system.rs` | Runs on the worker thread: silences apps, and links streams to devices and apps |
| `linux/graph.rs` | What PipeWire has said about devices, apps and settings. Makes no PipeWire calls |
| `linux/stream.rs` | Runs a callback on PipeWire's audio thread |
| `wiring.rs` | Chooses which channels to link |
| `buffers.rs`, `gate.rs`, `names.rs` | Helpers with no operating system code, tested on any system |

## How macOS differs

- macOS cannot move an app to another output. `set_app_output` returns an error for `Device`, so the engine captures the app and plays a copy.
- The tap silences the app only while something reads it. Closing the stream makes the app audible again.
- Without permission, a capture opens normally but every sample is 0. macOS has no public way to ask whether permission was given.
- macOS asks for permission on behalf of an app with an `Info.plist`. `cargo run` has none, so use `scripts/macos-app.sh`.

## How Linux differs

- PipeWire could move an app to another output, but `set_app_output` returns an error for `Device`. The engine plays a copy instead, so level meters work and gain changes without a gap.
- To silence an app, we make an output that nobody hears and set `target.node` and `target.object` on the app's streams. The output's name has our process id in it, because WirePlumber remembers where apps played.
- We make every link ourselves in `keep_linked`. PipeWire must not move our streams to another device.
- An app can open and close streams at any time, and PipeWire can restart. `System::update` runs after every event and makes PipeWire match what the engine asked for, so add new behaviour there.
- PipeWire's callbacks only add to `events`. `handle_events` does the work after the loop returns.
- A sandboxed app counts its processes from 1, so two apps can report the same process id. `Apps::number` gives the second one a made-up number.

## Rules

- Call Core Audio and PipeWire only from the worker thread. On macOS, while the permission prompt is open, Core Audio calls can block for over a minute and would freeze the window.
- If an open takes longer than `PATIENCE`, the engine gets a stream that is still opening. A later failure is not reported.
- `io_proc` in `macos/stream.rs` and `Context::process` in `linux/stream.rs` run on a real-time thread. Follow the audio thread rules in `crates/patchcable-core/AGENTS.md`.
- Every `unsafe` block needs a `// SAFETY:` comment that says why it is correct.
- Leave devices whose id starts with `AGGREGATE_PREFIX` out of lists. They are PatchCable's own.
