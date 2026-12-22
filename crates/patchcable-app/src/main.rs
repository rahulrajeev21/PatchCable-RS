#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use patchcable_app::app::App;
use patchcable_app::demo::DemoBackend;
use patchcable_core::backend::AudioBackend;

#[cfg(not(target_os = "macos"))]
use patchcable_app::demo::DemoBackend as SystemBackend;
#[cfg(target_os = "macos")]
use patchcable_audio::macos::CoreAudioBackend as SystemBackend;

fn main() -> iced::Result {
    if cfg!(not(target_os = "macos")) || std::env::args().any(|arg| arg == "--demo") {
        run::<DemoBackend>("PatchCable (demo devices)")
    } else {
        run::<SystemBackend>("PatchCable")
    }
}

fn run<B: AudioBackend + Default + 'static>(title: &'static str) -> iced::Result {
    iced::application(|| App::new(B::default()), App::update, App::view)
        .title(title)
        .theme(App::theme)
        .subscription(App::subscription)
        .window_size((1180.0, 720.0))
        .run()
}
