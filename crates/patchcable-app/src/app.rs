//! The window's state, and everything around the patchbay canvas.

use std::path::PathBuf;

use iced::widget::{button, canvas, column, container, row, space, stack, text};
use iced::{Element, Fill, Subscription, Task, Theme, color, keyboard, window};

use patchcable_core::backend::AudioBackend;
use patchcable_core::graph::{CableId, NodeId};

use crate::patchbay::Patchbay;
use crate::session::{FRAME, REFRESH_EVERY, Session};
use crate::tray::Tray;
use crate::{help, shortcuts, tray};

/// What the footer says at first.
const HINT: &str = "Drag between jacks to plug in. On a cable: click to mute, scroll for gain, right-click to unplug.";

#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    Tick,
    Connect { source: NodeId, dest: NodeId },
    Unplug(CableId),
    UnplugNode(NodeId),
    ToggleMute(CableId),
    ChangeGain(CableId, f32),
    ClearCables,
    Refresh,
    SavePreset,
    LoadPreset,
    ToggleHelp,
    CloseHelp,
    WindowOpened(window::Id),
    HideWindow,
    ShowWindow,
    Quit,
}

pub struct App<B: AudioBackend> {
    pub session: Session<B>,
    show_help: bool,
    window: Option<window::Id>,
    hidden: bool,
    tray: Option<Tray>,
}

impl<B: AudioBackend> App<B> {
    /// Plugs in the cables saved in `preset_file`, if there are any.
    pub fn new(backend: B, preset_file: Option<PathBuf>) -> Self {
        Self {
            session: Session::new(backend, preset_file, HINT),
            show_help: false,
            window: None,
            hidden: false,
            tray: None,
        }
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        let mut task = Task::none();
        match message {
            Message::Tick => self.session.tick(),
            Message::Refresh => self.session.refresh(),
            Message::Connect { source, dest } => self.session.connect(source, dest),
            Message::Unplug(cable) => self.session.unplug(cable),
            Message::UnplugNode(node) => self.session.unplug_node(node),
            Message::ToggleMute(cable) => self.session.toggle_mute(cable),
            Message::ChangeGain(cable, change) => self.session.change_gain(cable, change),
            Message::ClearCables => self.session.clear_cables(),
            Message::SavePreset => self.session.save_preset(),
            Message::LoadPreset => self.session.load_preset(),
            Message::ToggleHelp => self.show_help = !self.show_help,
            Message::CloseHelp => self.show_help = false,
            Message::WindowOpened(id) => {
                self.window = Some(id);
                // Without a tray icon the app still works, but the window cannot be hidden.
                self.tray = Tray::new()
                    .inspect_err(|error| eprintln!("No tray icon: {error}"))
                    .ok();
            }
            Message::HideWindow => {
                if let Some(id) = self.window.filter(|_| self.tray.is_some()) {
                    self.hidden = true;
                    // Some Linux desktops have no tray, and Wayland cannot hide a window. A minimized one can
                    // always be found again.
                    task = if cfg!(target_os = "linux") {
                        window::minimize(id, true)
                    } else {
                        window::set_mode(id, window::Mode::Hidden)
                    };
                }
            }
            Message::ShowWindow => {
                if let Some(id) = self.window {
                    let show = if self.hidden && cfg!(not(target_os = "linux")) {
                        window::set_mode(id, window::Mode::Windowed)
                    } else {
                        Task::none()
                    };
                    self.hidden = false;
                    task = Task::batch([show, window::minimize(id, false)])
                        .chain(window::gain_focus(id));
                }
            }
            Message::Quit => task = iced::exit(),
        }
        task
    }

    pub fn view(&self) -> Element<'_, Message> {
        let muted_text = color!(0x94a3b8);
        let action = |label, message| button(label).style(button::secondary).on_press(message);
        let mut header = row![
            text("PatchCable").size(22),
            space::horizontal(),
            action("Save", Message::SavePreset),
            action("Load", Message::LoadPreset),
            action("Clear cables", Message::ClearCables),
        ];
        if self.tray.is_some() {
            header = header.push(action("Hide window", Message::HideWindow));
        }
        let header = header
            .push(action("Help", Message::ToggleHelp))
            .spacing(8)
            .padding([10, 20])
            .align_y(iced::Center);

        let titles = row![
            text("Sources").color(muted_text),
            space::horizontal(),
            text("Destinations").color(muted_text),
        ]
        .padding([4, 20]);

        let footer = row![
            text(self.session.status()).size(13).color(muted_text),
            space::horizontal(),
            text(self.session.counts()).size(13).color(muted_text),
        ]
        .padding([8, 20]);

        let bar = |content| {
            container(content)
                .style(|_| container::background(color!(0x0f1218)).color(color!(0xf1f5f9)))
        };
        let window = column![
            bar(header),
            titles,
            canvas(Patchbay {
                board: self.session.board()
            })
            .width(Fill)
            .height(Fill),
            bar(footer),
        ];
        let mut layers = stack![window];
        if self.show_help {
            let file = self.session.preset_file();
            let file = file.map(|file| file.display().to_string());
            layers = layers.push(help::view(file, self.tray.is_some()));
        }
        layers.into()
    }

    pub fn theme(&self) -> Theme {
        Theme::custom(
            "PatchCable",
            iced::theme::Palette {
                background: color!(0x14171d),
                text: color!(0xebf0f8),
                primary: color!(0x38bdf8),
                ..iced::theme::Palette::DARK
            },
        )
    }

    pub fn subscription(&self) -> Subscription<Message> {
        // iced redraws the window after every message, so only tick fast while there are meters to see.
        let tick = if self.hidden || self.session.board().cables().is_empty() {
            REFRESH_EVERY
        } else {
            FRAME
        };
        Subscription::batch([
            iced::time::every(tick).map(|_| Message::Tick),
            window::open_events().map(Message::WindowOpened),
            keyboard::listen().filter_map(shortcuts::message),
            tray::events(),
        ])
    }
}
