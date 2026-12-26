# AGENTS.md

PatchCable is an audio patchbay written in Rust. The user drags cables from sources (apps, microphones) to destinations (speakers, virtual devices). Real audio works on macOS and Linux. On Windows the window shows made-up devices and plays no sound.

## Read this first

Before you edit a file, read the `AGENTS.md` for its crate:

| You are editing | Also read |
| :--- | :--- |
| `crates/patchcable-core/` | `crates/patchcable-core/AGENTS.md` |
| `crates/patchcable-app/` | `crates/patchcable-app/AGENTS.md` |
| `crates/patchcable-audio/` | `crates/patchcable-audio/AGENTS.md` |

## Workflow

1. Search for the name you want to change: `git grep -n "name"`. Read the whole function and its callers.
2. Make the smallest change that does the task. Do not rename, reformat, or tidy other code.
3. Run the checks below. Fix the first error, then run them again.
4. Report which checks you ran and their result. If you could not run one, say so.

## Checks

Run these from the repository root, in this order:

```sh
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
```

- For one crate, add `-p patchcable-core` or `-p patchcable-app` to `cargo clippy` or `cargo test`.
- For one test: `cargo test -p patchcable-core preset_round_trip`. If it says `0 passed` everywhere, the name is wrong. That is not a pass.
- To open the window with made-up devices: `cargo run --release -- --demo`.
- To open the new Slint window: `cargo run --release -- --demo --slint`.
- To build the Mac app: `scripts/macos-app.sh`.
- To test Linux audio: `scripts/linux-trial.sh`. `cargo test` lists these tests as `ignored`.

## Where things are

| Path | Contents |
| :--- | :--- |
| `crates/patchcable-core/src/graph.rs` | Nodes (devices and apps) and cables |
| `crates/patchcable-core/src/preset.rs` | Saving and loading cables as text |
| `crates/patchcable-core/src/engine.rs` | Opens and closes audio streams to match the cables |
| `crates/patchcable-core/src/link.rs` | Carries one cable's audio between two threads |
| `crates/patchcable-core/src/mixer.rs` | Sample-rate conversion, gain, peak level, clamping |
| `crates/patchcable-core/src/backend.rs` | The `AudioBackend` trait that each operating system implements |
| `crates/patchcable-audio/src/linux/` | PipeWire backend for Linux |
| `crates/patchcable-audio/src/macos/` | Core Audio backend for macOS |
| `crates/patchcable-app/src/session.rs` | What the app does: cables, presets, status messages. No iced |
| `crates/patchcable-app/ui/` | The Slint window: how it looks |
| `crates/patchcable-app/src/slint_window.rs` | The Slint window: mouse, and what to draw |
| `crates/patchcable-app/src/rack.rs` | The Slint window: positions of cards, plugs and cables |
| `crates/patchcable-app/src/app.rs` | The iced window: messages, header, footer |
| `crates/patchcable-app/src/help.rs` | The help screen |
| `crates/patchcable-app/src/shortcuts.rs` | Keyboard shortcuts |
| `crates/patchcable-app/src/storage.rs` | The folder for saved files |
| `crates/patchcable-app/src/tray.rs` | The menu bar or tray icon |
| `crates/patchcable-app/src/patchbay.rs` | Draws cards and cables, handles the mouse |
| `crates/patchcable-app/src/layout.rs` | Positions of cards and cables |
| `crates/patchcable-app/src/demo.rs` | The made-up devices and apps |
| `scripts/linux-trial.sh` | Tests Linux audio against a private copy of PipeWire |
| `scripts/macos-app.sh` | Builds the Mac app |

## Rules

1. `patchcable-core` must not contain operating system code or `unsafe`, and must not depend on another crate in this repository.
2. The core reaches the operating system only through `AudioBackend`.
3. Do not add a dependency unless the task asks for one.
4. Do not add GitHub Actions or other CI. Builds and tests run locally.
5. Do not commit `target/` or built programs. Commit `Cargo.lock` when it changes.
6. Keep the copyright notice in `LICENSE`.
7. If you change a control, update the table in `README.md` and the lists in `crates/patchcable-app/ui/help.slint` and `src/help.rs`.

## Style

- Do not use `unwrap`, `expect`, or `panic!` outside tests. Handle the `None` or `Err`, or return it.
- Do not silence a compiler or clippy warning with `#[allow]`. Fix its cause.
- Comment only what the code cannot show, such as a reason or a rule.
- Do not guess a library function. Run `cargo doc --no-deps -p rtrb` or search the crate's source in `~/.cargo/registry/src/`.
- When you fix a bug, first add a test that fails, then fix the code. Do not weaken, skip, or delete a test to make it pass.
