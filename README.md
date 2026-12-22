# PatchCable

An audio patchbay with cables you can see. Plug microphones, apps, speakers and virtual devices into each other.

![PatchCable's window, with cables between apps, a microphone and outputs](assets/screenshot.png)

This is an independent Rust version of [PatchCable by Jishnu Girish](https://github.com/codeHeavy/PatchCable).

**It is a prototype.** The routing engine works, but the devices and apps in the window are made up, and it plays no
sound yet. macOS audio comes first, then Linux and Windows.

## Run it

You need [Rust](https://rustup.rs) 1.88 or newer.

```sh
cargo run --release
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

## Code

| Folder | What it holds |
| :--- | :--- |
| `crates/patchcable-core` | Routing, presets and mixing, with no operating system code |
| `crates/patchcable-app` | The window, built with [iced](https://github.com/iced-rs/iced) |

Everything is built and tested locally:

```sh
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

## License

MIT. See [LICENSE](LICENSE).
