#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use patchcable_app::app::App;

fn main() -> iced::Result {
    iced::application(App::new, App::update, App::view)
        .title("PatchCable (demo devices)")
        .theme(App::theme)
        .subscription(App::subscription)
        .window_size((1180.0, 720.0))
        .run()
}
