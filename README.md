# PatchCable

An audio patchbay with cables you can see. Plug microphones, apps, speakers and virtual devices into each other.

![PatchCable's window, with cables between apps, a microphone and outputs](assets/screenshot.png)

This is an independent Rust version of [PatchCable by Jishnu Girish](https://github.com/codeHeavy/PatchCable).

**It is a prototype.** Real audio works on macOS 14.4 and newer. On Linux and Windows, the devices and apps in the
window are made up, and it plays no sound yet.

## Run it

You need [Rust](https://rustup.rs) 1.92 or newer.

On a Mac, build the app and open it:

```sh
scripts/macos-app.sh
open target/macos/PatchCable.app
```

The first time you plug in an app, macOS asks if PatchCable may record audio from other apps. If you say no, that app's
cables are silent. You can change this in System Settings, under Privacy & Security. macOS asks again after each rebuild
that changes the app.

On Linux and Windows, or to try the window with made-up devices on a Mac:

```sh
cargo run --release -- --demo
```

Leave out `--release` and drawing can be slow on a computer without a usable graphics card.

## Controls

| Action | Control |
| :--- | :--- |
| Plug in a cable | Drag from one jack to another, in either direction |
| Unplug a cable | Right-click the cable |
| Unplug everything from a device or app | Right-click its card |
| Mute or unmute a cable | Click the cable |
| Change a cable's gain, from 0% to 200% | Scroll over the cable |
| Scroll a list of devices | Scroll over that side |
| Save the cables | **Save**, or `Ctrl+S` (`Cmd+S` on macOS) |
| Load the saved cables | **Load**, or `Ctrl+L` (`Cmd+L` on macOS) |
| Look for new devices and apps now | `F5` or `R` (it also happens every second) |
| Hide the window and keep the cables working | **Hide window** |
| Bring the window back | Click the icon in the menu bar or tray |
| Quit while the window is hidden | Right-click the icon, then **Quit** |
| Show or hide the help | **Help**, `F1` or `H` (`Esc` also closes it) |

Saved cables are plugged in again when the app starts. The help shows where the file is. The demo devices have their own
file. On Linux, **Hide window** minimizes the window, because not every desktop has a tray.

## Code

| Folder | What it holds |
| :--- | :--- |
| `crates/patchcable-core` | Routing, presets and mixing, with no operating system code |
| `crates/patchcable-audio` | Devices and apps on macOS |
| `crates/patchcable-app` | The window, built with [iced](https://github.com/iced-rs/iced) |

Everything is built and tested locally:

```sh
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

## License

MIT. See [LICENSE](LICENSE).
