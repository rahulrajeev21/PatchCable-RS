# patchcable-core

Routing, presets, and mixing, with no operating system code. Read the root `AGENTS.md` first.

Check your work: `cargo test -p patchcable-core`

## Graph (`graph.rs`)

- Change cables only with the `Switchboard` methods, such as `connect`, `move_cable`, `disconnect`, `set_gain`, and `toggle_mute`.
- Every method that changes a node or cable the engine cares about must do `self.version += 1`. Without it, the engine ignores the change.
- `move_cable` gives the cable a new `CableId`. The engine keeps a cable's route for as long as its id stays the same.
- A `NodeId` or `CableId` is not an index. Use `board.node(id)` or `board.cable(id)`, and handle `None`.
- A cable goes from a `NodeSide::Source` node to a `NodeSide::Destination` node.

## Presets (`preset.rs`)

A line is `CABLE|source name|destination name|gain|muted`. Old files must keep loading. If you change the format, extend the `preset_round_trip` test.

## Engine (`engine.rs`)

`Engine::sync` runs every frame on the main thread. If the switchboard's version changed, `apply` compares the cables with what is running and changes only the difference.

An app's cable takes one of two paths:

1. The system plays the app straight to the device (`AppOutput::Device`). This needs an unmuted cable at 100% gain. No audio passes through PatchCable.
2. The system silences the app (`AppOutput::Silenced`), and the engine captures it and plays a copy.

If the app has several cables, one can take path 1 and the rest are captured.

Keep these true:

- A change to one cable must not reopen streams that other cables use. `changes_do_not_reopen_other_streams` tests this.
- When an app has no cables left, or the engine is dropped, its output is restored.
- A problem goes into `issues`. It does not stop the other cables.

## Audio thread rules

These run on real-time audio threads: `CaptureWorker::process`, `RenderWorker::process`, `LinkList::update`, `LinkWriter::push`, `LinkReader::mix_into`, and everything in `mixer.rs`. In them:

- Do not allocate or free memory. This means no `Vec::new`, `push` past the capacity, `Box`, `String`, or `format!`, and no dropping of a link.
- Do not lock, print, read files, or wait.
- To free a removed link, send it back to the main thread through `removed`, as `LinkList::update` does.
- Gain, mute, and levels are shared through atomics in `link.rs`.

Audio samples are interleaved `f32`. A frame is one sample per channel, so `samples = frames * channels`. Inside a link, every frame is stereo.

## Delay between devices

Two devices never run at exactly the same speed. `LinkReader` keeps a small backlog, and changes the playback speed by up to 0.3% to hold it steady. `clocks_that_drift_apart_do_not_click` tests this. When audio runs out, the link fades out and waits, so an app can pause and resume.

## Change the `AudioBackend` trait (`backend.rs`)

Edit all of these together. The compiler reports any you miss:

1. The trait in `src/backend.rs`.
2. Its caller in `src/engine.rs`.
3. `Mock` in `tests/engine.rs`.
4. `DemoBackend` in `crates/patchcable-app/src/demo.rs`, and any real backend.

Dropping a backend's `Stream` must stop its callback, and must not return until the callback has finished.

## Tests

| File | Tests |
| :--- | :--- |
| `tests/graph.rs` | Nodes, cables, presets |
| `tests/mixer.rs` | Sample rates, gain, channels |
| `tests/link.rs` | Buffer limits, fades, two threads, clocks that drift |
| `tests/engine.rs` | Streams and app outputs, with a mock system |

In `tests/engine.rs`, start with `Rig::new()` and plug cables with `rig.plug("mic", "headphones")`. The mock never calls audio callbacks by itself: call `rig.mock.capture(...)`, then `rig.mock.render(...)`.
