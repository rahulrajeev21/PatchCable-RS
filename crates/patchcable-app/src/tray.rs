//! The icon in the menu bar (macOS) or system tray (Windows, Linux).

use std::io::Cursor;
use std::sync::Arc;

use iced::Subscription;
use iced::futures::channel::mpsc;
use iced::futures::{SinkExt, StreamExt};
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::app::Message;

const ICON: &[u8] = include_bytes!("../../../assets/tray.png");
const SHOW: &str = "show";
const QUIT: &str = "quit";

/// The icon stays for as long as this value does.
pub struct Tray {
    _icon: TrayIcon,
}

impl Tray {
    /// macOS and Windows need this to run on the main thread, after the window has opened.
    pub fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let menu = Menu::with_items(&[
            &MenuItem::with_id(SHOW, "Show PatchCable", true, None),
            &MenuItem::with_id(QUIT, "Quit", true, None),
        ])?;
        let icon = TrayIconBuilder::new()
            .with_icon(icon()?)
            .with_title(if cfg!(target_os = "linux") {
                "PatchCable"
            } else {
                "" // macOS would write it next to the icon.
            })
            .with_tooltip("PatchCable")
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()?;
        Ok(Self { _icon: icon })
    }
}

fn icon() -> Result<Icon, Box<dyn std::error::Error>> {
    let mut reader = png::Decoder::new(Cursor::new(ICON)).read_info()?;
    let size = reader.output_buffer_size().ok_or("the icon is too large")?;
    let mut pixels = vec![0; size];
    let info = reader.next_frame(&mut pixels)?;
    Ok(Icon::from_rgba(pixels, info.width, info.height)?)
}

/// Clicks on the icon and its menu. They can arrive on any thread, so they go through a channel.
pub fn events() -> Subscription<Message> {
    Subscription::run(|| {
        iced::stream::channel(16, async |mut output: mpsc::Sender<Message>| {
            let (sender, clicks) = mpsc::unbounded();
            let from_menu = sender.clone();
            MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
                if let Some(message) = menu_message(event.id.as_ref()) {
                    let _ = from_menu.unbounded_send(message);
                }
            })));
            TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
                if is_left_click(&event) {
                    let _ = sender.unbounded_send(Message::ShowWindow);
                }
            }));
            let _ = output.send_all(&mut clicks.map(Ok)).await;
        })
    })
}

fn menu_message(id: &str) -> Option<Message> {
    match id {
        SHOW => Some(Message::ShowWindow),
        QUIT => Some(Message::Quit),
        _ => None,
    }
}

fn is_left_click(event: &TrayIconEvent) -> bool {
    matches!(
        event,
        TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icon_can_be_read() {
        assert!(icon().is_ok());
    }

    #[test]
    fn menu_items_do_something() {
        assert_eq!(menu_message(SHOW), Some(Message::ShowWindow));
        assert_eq!(menu_message(QUIT), Some(Message::Quit));
    }
}
