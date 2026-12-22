# src/platform

`platform.odin` and `log.odin` are package `platform`, imported as `plat`. They must compile on every OS. The `win32/` folder is package `win32_platform`, imported as `win32_plat`, and is Windows only. Read the root `AGENTS.md` first.

Check your work:

```sh
odin test tests/platform
odin check src -target:windows_amd64
odin check tests/win32 -no-entry-point -target:windows_amd64
```

`odin check` finds type errors only. It cannot show that audio or window code works. For changes in `win32/`, ask for `build.bat test` and a manual run on Windows.

## Change the `Audio_Backend` interface

Edit all of these together:

1. The field in `Audio_Backend` in `platform.odin`.
2. The implementation, and its entry in `make_win32_audio_backend`, in `win32/win32_audio.odin`.
3. `mock_make_backend` in `tests/core/engine_test.odin`.
4. The caller in `src/core/`. Check the field for `nil` before you call it, as `engine.odin` does.

If you skip step 2 or 3 for a new field, the code still compiles and the field is `nil`.

## Logging (`log.odin`)

- `log_write` locks a mutex and opens the log file for every line. Never call it from an audio callback or once per frame.
- A line in the crash report is cut at 256 bytes. The last 64 lines are kept.

## Audio streams (`win32/win32_audio.odin`)

- Each open stream has its own worker thread: `capture_worker_proc` or `render_worker_proc`.
- `spawn_stream` waits up to 3 seconds for `ready_event`. On every exit path before the loop, a worker must set `s.init_ok` and then call `win32.SetEvent(s.ready_event)`.
- `win32_close_stream` sets `stop_flag` and joins the thread. The worker loop must keep checking `stop_flag`, and no wait may be endless.
- Device streams use the device's own sample rate with 1 or 2 channels. App capture is always 48000 Hz with 2 channels. Samples are `f32`.
- After a successful `GetBuffer`, always call `ReleaseBuffer`.

## COM rules

- Call a method as `obj.vtbl.Method(obj, ...)`. The object is always the first argument.
- `hr < 0` means failure. Check `hr` and also check the returned pointer for `nil`.
- Release every COM object once with `com_release`, on every path, including early `continue` and `return`.
- Free strings and formats returned by Windows with `CoTaskMemFree`.
- Each thread that uses COM calls `CoInitializeEx` first. It calls `CoUninitialize` only if that succeeded.

## COM declarations (`win32/win32_wasapi_com.odin`)

Do not reorder, remove, or insert fields in any `_VTable` struct, and do not change a GUID. The order must match the Windows headers. A mistake compiles and then crashes. Change this file only when the task needs it, and copy the order from Microsoft's documentation or headers, not from memory.

## Window (`win32/win32_window.odin`)

- `window_proc` fills `g_win.input`. `win32_window_poll_input` clears the one-frame fields (`..._pressed`, `..._released`, `key_...`, `scroll_delta`) before it reads new messages. A new one-frame field must be cleared there too.
- Pixels are `u32` in `0xAARRGGBB` form, top row first.
- `w.pixels` is replaced when the window is resized. Call `win32_window_framebuffer` each frame. Do not keep the old slice.
- The tray icon must be removed on every exit path with `tray_remove_icon`.
