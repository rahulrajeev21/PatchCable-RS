#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use patchcable_app::app::App;
use patchcable_app::demo::DemoBackend;
use patchcable_app::storage;
use patchcable_core::backend::AudioBackend;

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
use patchcable_app::demo::DemoBackend as SystemBackend;
#[cfg(target_os = "linux")]
use patchcable_audio::linux::PipeWireBackend as SystemBackend;
#[cfg(target_os = "macos")]
use patchcable_audio::macos::CoreAudioBackend as SystemBackend;

fn main() -> iced::Result {
    if cfg!(not(any(target_os = "linux", target_os = "macos")))
        || std::env::args().any(|arg| arg == "--demo")
    {
        run::<DemoBackend>("PatchCable (demo devices)", "demo.preset")
    } else {
        run::<SystemBackend>("PatchCable", "patchcable.preset")
    }
}

fn run<B>(title: &'static str, preset_file: &'static str) -> iced::Result
where
    B: AudioBackend + Default + 'static,
{
    let start = move || {
        let preset_file = storage::data_folder().map(|folder| folder.join(preset_file));
        App::new(B::default(), preset_file)
    };
    iced::application(start, App::update, App::view)
        .title(title)
        .theme(App::theme)
        .subscription(App::subscription)
        .window_size((1180.0, 720.0))
        .run()
}
