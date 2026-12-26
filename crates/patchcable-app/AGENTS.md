# patchcable-app

The window, built with Slint 1.19. Read the root `AGENTS.md` first.

| Files | Contents |
| :--- | :--- |
| `ui/window.slint`, `ui/parts.slint`, `ui/help.slint` | How the window looks |
| `src/window.rs`, `tests/window.rs` | The mouse, the keyboard, and what to draw |
| `src/rack.rs` | Where cards, plugs and cables are |
| `src/session.rs`, `tests/session.rs` | What the app does, without a window |
| `src/tray.rs` | The menu bar or tray icon |
| `src/demo.rs`, `src/storage.rs` | Made-up devices, and the folder for saved files |

Check your work: `cargo test -p patchcable-app`, then `cargo run --release -- --demo` if you have a screen.

`Session` and `SlintWindow` work with any `AudioBackend`. `main.rs` picks the real one or `DemoBackend`. Tests use `DemoBackend`.

## How the window works

1. The user does something, and `ui/window.slint` calls a callback, such as `pressed`.
2. `SlintWindow::connect_callbacks` passes it to a method of `Patchbay`, which changes the state.
3. `Patchbay::show` gives the window everything to draw. It runs after every callback and every tick.

- `.slint` files only draw and report the mouse. Decisions belong in Rust.
- `Rack` (`rack.rs`) finds cards, plugs and cables. Both `show` and the mouse methods use it, so that what you see is what you click. Its points are relative to the patchbay, below the header.
- Never replace a whole list with `set_cards` or `set_cables` yourself. Use `update`, which changes only the rows that differ. Replacing a list 30 times a second made the app very slow.
- A held plug keeps its cable in the switchboard until it is dropped.
- Properties written `from-x` in Slint are `from_x` in Rust.
- Slint is pinned to `=1.19.1`, because the test crate must match it exactly. Copy the style of the code in `ui/` before you try Slint features from examples for other versions.
- Tests find buttons and knobs by `accessible-label`.
- Slint's license asks for credit. Keep `AboutSlint` in `ui/help.slint` and the badge in `README.md`.

## Session (`session.rs`)

`Session` holds the cables, the audio engine and the status message.

- Do not use Slint or any other window library in `session.rs`.
- A method that changes the cables must end with `self.sync()`, so that the audio matches them.
- Test it in `tests/session.rs`, without a window.

## Tray icon, hiding and quitting

- `SlintWindow::run` creates the tray icon and listens to it. macOS and Windows need the icon to be created on the main thread after the app has started. Tests do not call `run`, so they have no icon.
- Cables must keep working while the window is hidden, so do not stop the ticks.
- On Linux the window is minimized, not hidden, because Wayland cannot hide a window and some desktops have no tray.
- Quit with `slint::quit_event_loop()`. Do not call `std::process::exit`, because it would skip closing the audio.
- Slint keeps a window for as long as it is shown, so `SlintWindow` hides it when it is dropped. Otherwise the engine would stay, and apps would not get their own sound back.

## Recipes

### Add a keyboard shortcut

1. Add the key to `Patchbay::key` in `src/window.rs`. If it is a letter, also add it to `latin`, for keyboards in other alphabets.
2. Add a line to `keyboard_shortcuts` in `tests/window.rs`.
3. Update the list in `ui/help.slint` and the controls in `README.md`.

### Add a button

1. In `ui/window.slint`, add `callback name();` and a `Key { text: "Label"; clicked => { root.name(); } }`.
2. In `connect_callbacks`, add `let act = self.handler();` and `window.on_name(move || act(&mut |p| p.session.method()));`.
3. Add a test like `knob_and_buttons`.

### Add a `NodeKind`

1. Add it to `NodeKind` in `crates/patchcable-core/src/graph.rs`, and fix each compiler error.
2. Add it to `SOURCE_ORDER` or `DEST_ORDER` in `src/rack.rs`. The compiler does not warn about this. If you forget, the node is not shown.
