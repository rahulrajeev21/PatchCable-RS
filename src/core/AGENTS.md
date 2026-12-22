# src/core

Package `core`: routing graph, audio engine, and UI. It must compile on every OS. Read the root `AGENTS.md` first.

Check your work: `odin test tests/core`

## Graph (`graph.odin`)

- Loop over all of `sb.nodes` or `sb.cables` and skip empty slots. Test `node.present` or `cable.active`. Used slots are not contiguous, so never loop to `node_count` or `cable_count`.
- A `Node_ID` or `Cable_ID` is not an array index. Use `find_node` or `find_cable`, then check the result for `nil`.
- Change cables only with `connect_cable`, `disconnect_cable`, `set_cable_gain`, and `toggle_cable_mute`.
- If you must write to a cable directly, also do `sb.graph_version += 1`. Without it the engine ignores the change. Keep `sb.cable_count` correct too.
- A cable goes from a `.Source` node to a `.Destination` node.
- Preset lines are `CABLE|source name|destination name|gain|muted`. Keep old preset files loading. If you change the format, extend `test_graph_preset_roundtrip`.

## Engine (`engine.odin`)

`engine_sync` runs every frame on the main thread. When `graph_version` has changed, `engine_rebuild_routes` closes all streams and opens them again.

An app cable takes one of two paths:

1. Windows redirects the app to the device (`set_app_default_output`). No audio passes through PatchCable.
2. PatchCable captures the app and mixes it. This is used when the gain is not 100%, the cable is muted, the redirect failed, or it is an extra cable from the same app.

### Audio thread rules

`on_source_capture` and `on_dest_render` run on audio threads. In them, and in everything they call:

- Do not allocate, log, lock, read files, or use `fmt`.
- Call only `proc "contextless"` or `proc "c"` procedures. If the compiler says `'context' has not been defined`, remove the call. Do not add `context = runtime.default_context()`.
- Keep the early return on `eng.reconciling`. The main thread sets it to 1 while it changes `sources`, `dests`, and `links`.

### Ring buffer (`ring_buffer.odin`)

- One thread writes and one thread reads. Never add a second of either.
- Only the reader may call `ring_read` and `ring_trim_backlog`.
- Keep the `.Acquire` and `.Release` arguments as they are.
- `RING_BUFFER_CAPACITY` must be a power of two.
- Counts are samples, not frames. `samples = frames * channels`.

## UI (`ui.odin`, `renderer.odin`)

The UI is redrawn from nothing each frame. `ui_update_and_render` handles input first, then draws, then returns one `UI_Action`.

- `HEADER_H`, `SUBHEADER_H`, `CONTENT_TOP`, and `FOOTER_H` are declared twice, in `ui_compute_layout` and `ui_update_and_render`. Change both.
- Each button's width is written twice: in the `point_in_rect` test and in the `draw_btn` call. Change both.
- The size and position of the help window (`mw`, `mh`, `mx0`, `my0`) are also written twice.
- `test_ui_help_overlay_and_tray_action` uses the position of the TRAY button.
- Text is ASCII only. Other characters are drawn as blanks. A character is `6 * scale` pixels wide.
- Colors are `rgba(r, g, b)`.

## Recipes

### Add a header button

1. Add a value to `UI_Action` in `ui.odin`.
2. In `ui_update_and_render`, add a `btn_..._x` position, a `point_in_rect` branch, and a `draw_btn` call.
3. Add a `case` to the `switch action` in `src/main.odin`. That switch is `#partial`, so the compiler does not warn if you forget.
4. Add a test like `test_ui_help_overlay_and_tray_action`.

### Add a keyboard shortcut

1. Add a `key_...` field to `Input_State` in `src/platform/platform.odin`.
2. In `src/platform/win32/win32_window.odin`, set it to `true` under `WM_KEYDOWN` in `window_proc`.
3. In the same file, set it to `false` in `win32_window_poll_input`. If you forget, the key stays pressed.
4. Use it in `ui_update_and_render`.
5. Update the help `rows` list and the table in `README.md`.

### Add a `Node_Kind`

1. Add the value to `Node_Kind` in `graph.odin` and run `odin check src -target:windows_amd64`. Fix each `Unhandled switch case`.
2. Add it to `left_kinds` or `right_kinds` in `ui_compute_layout`, and increase that array's size. The compiler does not warn about this. If you forget, the node is not shown.
3. If it is a device type, also add it to `Endpoint_Kind` in `src/platform/platform.odin`, to `upsert_endpoint_node`, and to `enum_flow_endpoints` in `win32_audio.odin`.
