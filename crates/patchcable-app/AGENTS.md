# patchcable-app

The window, built with iced 0.14. Read the root `AGENTS.md` first.

Check your work: `cargo test -p patchcable-app`, then `cargo run --release` if you have a screen.

## How iced works here

1. `App::view` builds the window from the current state. It cannot change anything.
2. The user does something, and iced sends a `Message`.
3. `App::update` changes the state. For anything about cables, presets or devices it calls a method of `Session`.
4. iced calls `view` again.

`Message::Tick` refreshes the meters about 30 times a second while there are cables. Once a second it also refreshes the devices and apps. With no cables, or while the window is hidden, it arrives only once a second, because iced redraws the window after every message.

`update` returns a `Task`, which is how the app asks iced to do something to the window. Most messages return `Task::none()`.

`App` and `Session` work with any `AudioBackend`. `main.rs` picks the real one or `DemoBackend`. Tests use `DemoBackend`.

The iced version is pinned to `=0.14.0`, because new versions change its functions. Examples found online are often for another version. Search `~/.cargo/registry/src/*/iced*-0.14*` instead.

## Session (`session.rs`)

`Session` holds the cables, the audio engine and the status message. PatchCable is moving from iced to Slint, and both windows use it.

- Do not use iced or any other window library in `session.rs`.
- A method that changes the cables must end with `self.sync()`, so that the audio matches them.
- Test it in `tests/session.rs`, without a window.

## Tray icon and hidden window

- `Tray` is created on `Message::WindowOpened`. macOS and Windows need it to be created on the main thread after the app has started.
- Clicks on the icon arrive through the subscription `tray::events`.
- Cables must keep working while the window is hidden, so do not stop `Tick`.
- `Message::Quit` returns `iced::exit()`. Do not call `std::process::exit`, because it would skip closing the audio.
- On Linux the window is minimized, not hidden, because Wayland cannot hide a window and some desktops have no tray.

## Patchbay (`patchbay.rs`, `layout.rs`)

- `Patchbay` draws on an iced canvas. `update` turns mouse events into messages, and `draw` draws.
- Dragging and scrolling are kept in the canvas `State`, not in `App`.
- Both `update` and `draw` find things with `Layout`. Put positions there, so that what you see is what you click.
- Points are relative to the canvas, not the window. Use `cursor.position_in(bounds)`.
- Later geometry is drawn over earlier geometry. Cables are drawn over cards.
- Do not use `frame.with_clip` around text. iced 0.14's software renderer puts the text in the wrong place. Use `shorten`.

## Recipes

### Add a header button

1. Add a value to `Message` in `app.rs`.
2. Add `action("Label", Message::Name)` to `header` in `App::view`.
3. Handle the message in `App::update`. The compiler tells you if you forget. If it changes cables or files, do the work in a `Session` method.
4. Add a test like `clear_button` in `tests/patchbay.rs`.

### Add a keyboard shortcut

1. Add the key to `message` in `shortcuts.rs`. Use `modifiers.command()`, which is Cmd on macOS and Ctrl elsewhere.
2. Add a line to `keyboard_shortcuts` in `tests/window.rs`.
3. Update the list in `help.rs` and the controls table in `README.md`.

### Add a mouse action on a card or cable

1. Add a value to `Message` in `app.rs`, and handle it in `App::update`.
2. In `Patchbay::update`, return `Some(Action::publish(message).and_capture())` for the event.
3. Add a test that calls `mouse(...)`, like `drag_to_plug_then_use_the_cable`.
4. Update the list in `help.rs` and the controls table in `README.md`.

### Add a `NodeKind`

1. Add it to `NodeKind` in `crates/patchcable-core/src/graph.rs`, and fix each compiler error.
2. Add it to `SOURCE_ORDER` or `DEST_ORDER` in `layout.rs`. The compiler does not warn about this. If you forget, the node is not shown.
