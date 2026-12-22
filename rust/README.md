# PatchCable in Rust

A Rust version of PatchCable, in progress. The Odin app in `../src` is still the one to use.

So far there is one crate, `patchcable-core`: the parts with no operating system code. It has no window and
does not play audio by itself.

| File in `crates/patchcable-core/src` | What it does | Odin source |
| :--- | :--- | :--- |
| `graph.rs` | Nodes (devices and apps) and the cables between them | `core/graph.odin` |
| `preset.rs` | Saves and loads cables; same file format as the Odin app | `core/graph.odin` |
| `mixer.rs` | Sample-rate conversion, gain, peak, clamp | `core/mixer.odin` |
| `link.rs` | Carries one cable's audio from a capture thread to an output thread | `core/ring_buffer.odin`, `core/engine.odin` |
| `engine.rs` | Opens and closes streams so that they match the cables | `core/engine.odin` |
| `backend.rs` | The trait each operating system will implement | `platform/platform.odin` |

## Commands

Run these from this folder:

```sh
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

## Differences from the Odin app

- Audio with different source and output sample rates no longer loses frames, which caused clicks.
- Changing a cable only touches that cable. Gain and mute do not reopen other streams.
- An app's output is restored when its last cable is unplugged, and when the engine is dropped.
- An app is only sent straight to an output by the operating system if that cable is unmuted and at 100% gain.
  Otherwise the engine asks the backend to silence the app and plays its own copy.

## Rules for the audio callbacks

`CaptureWorker::process` and `RenderWorker::process` in `engine.rs`, and everything they call, run on real-time
audio threads. They must not allocate, free memory, lock, log or block.
