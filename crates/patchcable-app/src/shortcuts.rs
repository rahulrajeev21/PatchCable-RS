//! Keyboard shortcuts.

use iced::keyboard::key::Named;
use iced::keyboard::{Event, Key};

use crate::app::Message;

/// `command()` is Cmd on macOS and Ctrl elsewhere.
pub fn message(event: Event) -> Option<Message> {
    let Event::KeyPressed {
        key,
        physical_key,
        modifiers,
        repeat: false,
        ..
    } = event
    else {
        return None;
    };
    if let Key::Named(named) = key {
        return match named {
            Named::F1 => Some(Message::ToggleHelp),
            Named::F5 => Some(Message::Refresh),
            Named::Escape => Some(Message::CloseHelp),
            _ => None,
        };
    }
    let letter = key.to_latin(physical_key)?.to_ascii_lowercase();
    if modifiers.command() {
        match letter {
            's' => Some(Message::SavePreset),
            'l' => Some(Message::LoadPreset),
            _ => None,
        }
    } else if modifiers.is_empty() {
        match letter {
            'h' => Some(Message::ToggleHelp),
            'r' => Some(Message::Refresh),
            _ => None,
        }
    } else {
        None
    }
}
