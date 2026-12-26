#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use patchcable_app::demo::DemoBackend;
use patchcable_app::session::Session;
use patchcable_app::storage;
use patchcable_app::window::{HINT, SlintWindow};
use patchcable_core::backend::AudioBackend;

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
use patchcable_app::demo::DemoBackend as SystemBackend;
#[cfg(target_os = "linux")]
use patchcable_audio::linux::PipeWireBackend as SystemBackend;
#[cfg(target_os = "macos")]
use patchcable_audio::macos::CoreAudioBackend as SystemBackend;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if cfg!(not(any(target_os = "linux", target_os = "macos"))) || has_flag("--demo") {
        run::<DemoBackend>("PatchCable (demo devices)", "demo.preset")
    } else {
        run::<SystemBackend>("PatchCable", "patchcable.preset")
    }
}

fn has_flag(flag: &str) -> bool {
    std::env::args().any(|arg| arg == flag)
}

fn run<B>(title: &'static str, preset_file: &'static str) -> Result<(), Box<dyn std::error::Error>>
where
    B: AudioBackend + Default + 'static,
{
    let preset_file = storage::data_folder().map(|folder| folder.join(preset_file));
    let session = Session::new(B::default(), preset_file, HINT);
    SlintWindow::new(session, title)?.run()?;
    Ok(())
}
