//! The window's state, and everything around the patchbay canvas.

use std::io::ErrorKind;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use iced::widget::{button, canvas, column, container, row, space, stack, text};
use iced::{Element, Fill, Subscription, Task, Theme, color, keyboard, window};

use patchcable_core::backend::AudioBackend;
use patchcable_core::engine::{Engine, Issue};
use patchcable_core::graph::{Cable, CableId, NodeId, Switchboard};
use patchcable_core::preset;

use crate::patchbay::Patchbay;
use crate::tray::Tray;
use crate::{help, shortcuts, tray};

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

/// How often to ask the system for its devices and apps.
const REFRESH_EVERY: Duration = Duration::from_secs(1);
/// How often to update the meters.
const FRAME: Duration = Duration::from_millis(33);

pub struct App<B: AudioBackend> {
    pub board: Switchboard,
    engine: Engine<B>,
    refreshed: Option<Instant>,
    status: String,
    preset_file: Option<PathBuf>,
    show_help: bool,
    window: Option<window::Id>,
    hidden: bool,
    tray: Option<Tray>,
}

impl<B: AudioBackend> App<B> {
    /// Plugs in the cables saved in `preset_file`, if there are any.
    pub fn new(backend: B, preset_file: Option<PathBuf>) -> Self {
        let mut app = Self {
            board: Switchboard::new(),
            engine: Engine::new(backend),
            refreshed: None,
            status: HINT.into(),
            preset_file,
            show_help: false,
            window: None,
            hidden: false,
            tray: None,
        };
        app.refresh();
        if app.preset_file.as_ref().is_some_and(|file| file.exists()) {
            app.load_preset();
        }
        app.engine.sync(&mut app.board);
        app
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        let mut task = Task::none();
        match message {
            // A slow tick can arrive slightly early, and must not wait for the next one.
            Message::Tick
                if self
                    .refreshed
                    .is_some_and(|t| t.elapsed() + FRAME < REFRESH_EVERY) => {}
            Message::Tick => {
                self.refresh();
            }
            Message::Refresh => {
                if self.refresh() {
                    self.status = "Looked for devices and apps".into();
                }
            }
            Message::Connect { source, dest } => {
                if self.board.connect(source, dest).is_ok() {
                    self.status = format!("Patched {} to {}", self.name(source), self.name(dest));
                }
            }
            Message::Unplug(cable) => {
                if self.board.disconnect(cable) {
                    self.status = "Cable unplugged".into();
                }
            }
            Message::UnplugNode(node) => {
                let count = self.board.disconnect_node(node);
                if count > 0 {
                    self.status = format!("Unplugged {count} cable(s)");
                }
            }
            Message::ToggleMute(cable) => {
                self.board.toggle_mute(cable);
                if let Some(cable) = self.board.cable(cable) {
                    let state = if cable.muted { "muted" } else { "unmuted" };
                    self.status = format!("Cable {state}");
                }
            }
            Message::ChangeGain(cable, change) => {
                if let Some(gain) = self.board.cable(cable).map(|c| c.gain) {
                    // Whole percentages, so that scrolling back up lands on exactly 100%.
                    self.board
                        .set_gain(cable, ((gain + change) * 100.0).round() / 100.0);
                }
                if let Some(cable) = self.board.cable(cable) {
                    self.status = format!("Cable gain: {}", percent(cable));
                }
            }
            Message::ClearCables => {
                self.board.clear_cables();
                self.status = "Cleared all cables".into();
            }
            Message::SavePreset => self.save_preset(),
            Message::LoadPreset => self.load_preset(),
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
        self.engine.sync(&mut self.board);
        task
    }

    /// Asks the system for its devices and apps. Returns whether that worked.
    fn refresh(&mut self) -> bool {
        self.refreshed = Some(Instant::now());
        match self.engine.refresh(&mut self.board) {
            Ok(()) => true,
            Err(error) => {
                self.status = format!("Could not list devices: {error}");
                false
            }
        }
    }

    fn save_preset(&mut self) {
        let Some(file) = &self.preset_file else {
            self.status = "Could not save: no folder for your data was found".into();
            return;
        };
        let text = preset::save(&self.board);
        let result = file
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(file, text));
        self.status = match result {
            Ok(()) => format!("Saved {} cable(s)", self.board.cables().len()),
            Err(error) => format!("Could not save: {error}"),
        };
    }

    fn load_preset(&mut self) {
        let text = match self.preset_file.as_ref().map(std::fs::read_to_string) {
            Some(Ok(text)) => text,
            Some(Err(error)) if error.kind() != ErrorKind::NotFound => {
                self.status = format!("Could not load: {error}");
                return;
            }
            _ => {
                self.status = "No saved cables yet".into();
                return;
            }
        };
        let saved = text.lines().filter(|l| l.starts_with("CABLE|")).count();
        let loaded = preset::load(&mut self.board, &text);
        self.status = if loaded == saved {
            format!("Loaded {loaded} cable(s)")
        } else {
            format!(
                "Loaded {loaded} of {saved} cables. The others need a device or app that is not here."
            )
        };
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

        let status = match self.engine.issues().first() {
            Some(Issue::StreamFailed { node, error }) => {
                format!("Could not open {}: {error}", self.name(*node))
            }
            Some(Issue::CannotSilenceApp { node, error }) => {
                format!("{} may be heard twice: {error}", self.name(*node))
            }
            None => self.status.clone(),
        };
        let counts = format!(
            "{} cables, {} devices and apps",
            self.board.cables().len(),
            self.board.nodes().len()
        );
        let footer = row![
            text(status).size(13).color(muted_text),
            space::horizontal(),
            text(counts).size(13).color(muted_text),
        ]
        .padding([8, 20]);

        let bar = |content| {
            container(content)
                .style(|_| container::background(color!(0x0f1218)).color(color!(0xf1f5f9)))
        };
        let window = column![
            bar(header),
            titles,
            canvas(Patchbay { board: &self.board })
                .width(Fill)
                .height(Fill),
            bar(footer),
        ];
        let mut layers = stack![window];
        if self.show_help {
            let file = self.preset_file.as_ref();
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
        let tick = if self.hidden || self.board.cables().is_empty() {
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

    fn name(&self, id: NodeId) -> &str {
        self.board.node(id).map_or("a device", |n| &n.name)
    }
}

pub fn percent(cable: &Cable) -> String {
    format!("{:.0}%", cable.gain * 100.0)
}
