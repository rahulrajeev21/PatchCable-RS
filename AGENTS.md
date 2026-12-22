# AGENTS.md

PatchCable is a Windows audio patchbay written in Odin. The user drags cables between audio sources (apps, microphones) and destinations (speakers, virtual buses). There are no third-party dependencies.

## Read this first

Before you edit a file, read the `AGENTS.md` for its folder:

| You are editing | Also read |
| :--- | :--- |
| `src/core/` | `src/core/AGENTS.md` |
| `src/platform/` or `src/platform/win32/` | `src/platform/AGENTS.md` |
| `tests/` | `tests/AGENTS.md` |

## Workflow

1. Search for the name you want to change: `git grep -n "name"`. Read the whole procedure and its callers.
2. Make the smallest change that does the task. Do not rename, reformat, or tidy other code.
3. Run the checks below. Fix the first error, then run them again.
4. Report which checks you ran and their result. If you could not run one, say so.

## Checks

Run every command from the repository root.

On any OS:

```sh
odin check src -target:windows_amd64
odin check tests/win32 -no-entry-point -target:windows_amd64
odin test tests/core
odin test tests/platform
```

`odin check` prints nothing when it succeeds. `-target:windows_amd64` is required on macOS and Linux: without it, `src` does not compile there.

On Windows only:

```bat
build.bat
build.bat test
```

- `build.bat` makes `build\debug\PatchCable.exe`. It needs Odin, the Windows SDK, and MSVC.
- `build.bat test` runs all three test folders. `tests/win32` needs a real Windows machine with audio.
- A misspelled argument to `build.bat` runs a debug build. It does not show an error.

On macOS and Linux you cannot build or run the app. Say that the change was not tested on Windows.

## Where things are

| Path | Contents |
| :--- | :--- |
| `src/main.odin` | Startup, main loop, preset file, handling of each `UI_Action` |
| `src/core/graph.odin` | Nodes, cables, preset text format |
| `src/core/engine.odin` | Opens streams and moves audio from sources to destinations |
| `src/core/mixer.odin` | Gain, resampling, peak level, clamping |
| `src/core/ring_buffer.odin` | Lock-free buffer between two audio threads |
| `src/core/ui.odin` | Layout, mouse and keyboard handling, drawing of the window |
| `src/core/renderer.odin` | Pixels, rectangles, cables, 5x7 font |
| `src/platform/platform.odin` | Shared types and the `Audio_Backend` interface |
| `src/platform/log.odin` | Logger |
| `src/platform/win32/win32_audio.odin` | WASAPI audio backend |
| `src/platform/win32/win32_wasapi_com.odin` | Windows COM declarations |
| `src/platform/win32/win32_window.odin` | Window, input, system tray |
| `src/platform/win32/win32_crash.odin` | Crash reports |

## Rules

1. Only `src/main.odin`, `src/platform/win32/`, and `tests/win32/` may use Windows APIs. `src/core/` must not import `platform/win32` or `core:sys/windows`.
2. `src/core/` calls the operating system through `plat.Audio_Backend`.
3. Do not add dependencies.
4. Do not commit `build/`, `logs/`, `*.exe`, or `*.preset`.
5. If you change a control or shortcut, update the table in `README.md` and the `rows` list in `src/core/ui.odin`.

## Odin syntax

Odin is not Go, Rust, or C. Copy the style of nearby code.

```odin
MAX_THINGS :: 64                             // constant
count := 0                                   // new variable
count = 1                                    // assign
add :: proc(a: int, b: int) -> int {         // procedure
	return a + b
}
for i in 0 ..< MAX_THINGS {}                 // 0 to 63
label := count > 0 ? "some" : "none"         // ternary
node: ^Node = nil                            // pointer; read the value with node^
fields := node.name_len                      // pointer fields use a dot
cable, ok := connect_cable(sb, a_id, b_id)   // several results
defer free(thing)                            // runs at end of scope
```

- There are no methods, classes, exceptions, or `while`. Use `for condition {}`.
- Indent with tabs. Types are `Ada_Case`, procedures and variables are `snake_case`, constants are `UPPER_CASE`.
- Mark helpers used in one file with `@(private="file")`.
- The code has no comments. Use clear names. Add a comment only for a reason the code cannot show.
- File calls in `core:os` return an error. Test it with `err == nil`, as `src/main.odin` does.
- Do not guess a library procedure. Search the folder that `odin root` prints, in `core/`.

## Memory

- `context.temp_allocator` is cleared at the start of every frame. `fmt.tprintf` uses it. Never keep that text in a struct.
- Store text in a fixed buffer plus a length: write with `plat.copy_str_to_buf`, read with `plat.buf_to_str`.
- `core.Audio_Engine` is about 4 MB. Create it with `new`. Never put it in a local variable.

## Debugging

The app has no console. Use `plat.log_info`, `plat.log_warn`, or `plat.log_error`.

- Debug build: `build\debug\logs\patchcable.log`
- Release build: `%LOCALAPPDATA%\PatchCable\logs\patchcable.log`
- Crash reports are in the same `logs` folder.
