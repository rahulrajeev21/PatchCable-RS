# patchcable-app

The window, built with iced 0.14. Read the root `AGENTS.md` first.

Check your work: `cargo test -p patchcable-app`, then `cargo run --release` if you have a screen.

## How iced works here

1. `App::view` builds the window from the current state. It cannot change anything.
2. The user does something, and iced sends a `Message`.
3. `App::update` changes the state, then calls `engine.sync`.
4. iced calls `view` again.

`Message::Tick` arrives about 30 times a second and refreshes the meters. Once a second it also refreshes the devices and apps.

`App` works with any `AudioBackend`. `main.rs` picks the real one or `DemoBackend`. Tests use `DemoBackend`.

The iced version is pinned to `=0.14.0`, because new versions change its functions. Examples found online are often for another version. Search `~/.cargo/registry/src/*/iced*-0.14*` instead.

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
2. Add a `button("Label").on_press(Message::Name)` to `header` in `App::view`.
3. Handle the message in `App::update`. The compiler tells you if you forget.
4. Add a test like `clear_button` in `tests/patchbay.rs`.

### Add a mouse action on a card or cable

1. Add a value to `Message` in `app.rs`, and handle it in `App::update`.
2. In `Patchbay::update`, return `Some(Action::publish(message).and_capture())` for the event.
3. Add a test that calls `mouse(...)`, like `drag_to_plug_then_use_the_cable`.
4. Update the controls table in `README.md`.

### Add a `NodeKind`

1. Add it to `NodeKind` in `crates/patchcable-core/src/graph.rs`, and fix each compiler error.
2. Add it to `SOURCE_ORDER` or `DEST_ORDER` in `layout.rs`. The compiler does not warn about this. If you forget, the node is not shown.
