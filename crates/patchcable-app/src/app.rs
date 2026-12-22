//! The window's state, and everything around the patchbay canvas.

use std::time::{Duration, Instant};

use iced::widget::{button, canvas, column, container, row, space, text};
use iced::{Element, Fill, Subscription, Theme, color};

use patchcable_core::backend::AudioBackend;
use patchcable_core::engine::{Engine, Issue};
use patchcable_core::graph::{Cable, CableId, NodeId, Switchboard};

use crate::patchbay::Patchbay;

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
}

/// How often to ask the system for its devices and apps.
const REFRESH_EVERY: Duration = Duration::from_secs(1);

pub struct App<B: AudioBackend> {
    pub board: Switchboard,
    engine: Engine<B>,
    refreshed: Option<Instant>,
    status: String,
}

impl<B: AudioBackend> App<B> {
    pub fn new(backend: B) -> Self {
        let mut app = Self {
            board: Switchboard::new(),
            engine: Engine::new(backend),
            refreshed: None,
            status: HINT.into(),
        };
        app.update(Message::Tick);
        app
    }

    pub fn update(&mut self, message: Message) {
        match message {
            Message::Tick if self.refreshed.is_some_and(|t| t.elapsed() < REFRESH_EVERY) => {}
            Message::Tick => {
                self.refreshed = Some(Instant::now());
                if let Err(error) = self.engine.refresh(&mut self.board) {
                    self.status = format!("Could not list devices: {error}");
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
        }
        self.engine.sync(&mut self.board);
    }

    pub fn view(&self) -> Element<'_, Message> {
        let muted_text = color!(0x94a3b8);
        let header = row![
            text("PatchCable").size(22),
            space::horizontal(),
            button("Clear cables")
                .style(button::secondary)
                .on_press(Message::ClearCables),
        ]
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
        column![
            bar(header),
            titles,
            canvas(Patchbay { board: &self.board })
                .width(Fill)
                .height(Fill),
            bar(footer),
        ]
        .into()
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
        iced::time::every(Duration::from_millis(33)).map(|_| Message::Tick)
    }

    fn name(&self, id: NodeId) -> &str {
        self.board.node(id).map_or("a device", |n| &n.name)
    }
}

pub fn percent(cable: &Cable) -> String {
    format!("{:.0}%", cable.gain * 100.0)
}
