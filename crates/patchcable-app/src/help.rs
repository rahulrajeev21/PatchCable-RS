//! The help screen, shown over the window.

use iced::widget::{button, center, column, container, mouse_area, opaque, row, space, text};
use iced::{Element, Fill, Theme, border, color};

use crate::app::Message;

const COMMAND: &str = if cfg!(target_os = "macos") {
    "Cmd"
} else {
    "Ctrl"
};

/// Keep this the same as the controls table in `README.md`.
fn controls() -> [(String, &'static str); 11] {
    [
        ("Drag from jack to jack".into(), "Plug in a cable"),
        ("Right-click a cable".into(), "Unplug it"),
        ("Right-click a card".into(), "Unplug everything from it"),
        ("Click a cable".into(), "Mute or unmute it"),
        ("Scroll over a cable".into(), "Change its gain, 0% to 200%"),
        ("Scroll over a side".into(), "Scroll that list"),
        (format!("{COMMAND}+S"), "Save the cables"),
        (format!("{COMMAND}+L"), "Load the saved cables"),
        ("F5 or R".into(), "Look for devices and apps now"),
        ("F1 or H".into(), "Show or hide this help"),
        ("Esc".into(), "Close this help"),
    ]
}

pub fn view(preset_file: Option<String>, has_tray: bool) -> Element<'static, Message> {
    let quiet = color!(0x94a3b8);
    let title = row![
        text("Controls").size(20),
        space::horizontal(),
        button("Close")
            .style(button::secondary)
            .on_press(Message::CloseHelp),
    ]
    .align_y(iced::Center);

    let rows = controls().map(|(control, action)| {
        row![
            text(control).size(14).color(color!(0x38bdf8)).width(210),
            text(action).size(14),
        ]
        .into()
    });

    let mut card = column![title, column(rows).spacing(8)].spacing(16);
    if has_tray {
        let place = if cfg!(target_os = "macos") {
            "menu bar"
        } else {
            "tray"
        };
        let note = format!(
            "Hide window keeps your cables working. Click the PatchCable icon in the {place} to come back."
        );
        card = card.push(text(note).size(13).color(quiet));
    }
    if let Some(file) = preset_file {
        card = card.push(text(format!("Saved cables: {file}")).size(13).color(quiet));
    }

    let card = container(card)
        .padding(20)
        .width(Fill)
        .max_width(560)
        .style(|_: &Theme| {
            container::background(color!(0x161a22))
                .color(color!(0xe2e8f0))
                .border(border::rounded(8).color(color!(0x38bdf8)).width(1))
        });
    let backdrop = center(opaque(card))
        .style(|_: &Theme| container::background(color!(0x000000, 0.6)))
        .padding(20);
    opaque(mouse_area(backdrop).on_press(Message::CloseHelp))
}
