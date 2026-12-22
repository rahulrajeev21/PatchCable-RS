# patchcable-audio

Real audio for each operating system. Only macOS is done. Read the root `AGENTS.md` first.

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

## Files

| File in `src` | What it does |
| :--- | :--- |
| `macos/mod.rs` | `CoreAudioBackend`, which implements `AudioBackend` |
| `macos/tap.rs` | Captures and silences an app |
| `macos/stream.rs` | Runs a callback on a device's audio thread |
| `macos/processes.rs` | Lists processes that use audio, and groups helpers under their app |
| `macos/property.rs` | Reads and writes Core Audio properties |
| `buffers.rs`, `names.rs` | Helpers with no operating system code, tested on any system |

## How macOS differs

- macOS cannot move an app to another output. `set_app_output` returns an error for `Device`, so the engine captures the app and plays a copy.
- The tap silences the app only while something reads it. Closing the stream makes the app audible again.
- Without permission, a capture opens normally but every sample is 0. macOS has no public way to ask whether permission was given.
- macOS asks for permission on behalf of an app with an `Info.plist`. `cargo run` has none, so use `scripts/macos-app.sh`.

## Rules

- `io_proc` in `stream.rs` runs on a real-time thread. Follow the audio thread rules in `crates/patchcable-core/AGENTS.md`.
- Every `unsafe` block needs a `// SAFETY:` comment that says why it is correct.
- Leave devices whose id starts with `AGGREGATE_PREFIX` out of lists. They are PatchCable's own.
