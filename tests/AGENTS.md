# tests

Tests use Odin's `core:testing`. Read the root `AGENTS.md` first.

| Folder | Tests | Runs on |
| :--- | :--- | :--- |
| `tests/core` | `src/core` | any OS |
| `tests/platform` | `src/platform/*.odin` | any OS |
| `tests/win32` | `src/platform/win32` | Windows with audio |

## Run

From the repository root:

```sh
odin test tests/core
odin test tests/platform
```

Run one test (package name, then test name):

```sh
odin test tests/core -define:ODIN_TEST_NAMES=core_tests.test_mixer_summing_and_clamp
```

The packages are `core_tests`, `platform_tests`, and `win32_tests`. If you see `No tests to run`, the name is wrong. That is not a pass.

On macOS and Linux, type-check the Windows tests with:

```sh
odin check tests/win32 -no-entry-point -target:windows_amd64
```

## Write a test

Add it to the existing file for that module, such as `tests/core/graph_test.odin`:

```odin
@(test)
test_graph_new_board_is_empty :: proc(t: ^testing.T) {
	sb := new(core.Switchboard)
	defer free(sb)
	core.switchboard_init(sb)

	testing.expect_value(t, sb.cable_count, 0)
	testing.expect(t, core.find_node(sb, core.INVALID_NODE) == nil, "Invalid ID should find nothing")
}
```

- Tests in one folder run at the same time on several threads. Do not share global variables or files between them.
- Create `core.Audio_Engine` with `new`. It is about 4 MB.
- For nodes, use `make_ep` and `make_app` in `graph_test.odin`. They are private to that file.
- For the engine, use `mock_make_backend` in `engine_test.odin`, also private to its file. The mock never calls audio callbacks by itself: call `capture_cb` and then `render_cb`, as `test_engine_mic_to_headphones_audio_flow` does.
- For the UI, build a `plat.Input_State`, call `core.ui_update_and_render`, and check the state or the returned action.
- A new `_test.odin` file in an existing folder is found automatically. A new test folder needs a new label in `build.bat`.

## Rules

- When you fix a bug, first add a test that fails, then fix the code.
- Do not weaken, skip, or delete a test to make it pass.
