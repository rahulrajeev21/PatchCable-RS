//! What the app does, whatever draws its window: cables, presets, devices and status messages.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use patchcable_core::backend::AudioBackend;
use patchcable_core::engine::{Engine, Issue};
use patchcable_core::graph::{Cable, CableId, ConnectError, NodeId, Switchboard};
use patchcable_core::preset;

const HINT: &str = "Drag between jacks to plug in. On a cable: click to mute, scroll for gain, right-click to unplug.";

/// How often to ask the system for its devices and apps.
pub const REFRESH_EVERY: Duration = Duration::from_secs(1);
/// How often to update the meters.
pub const FRAME: Duration = Duration::from_millis(33);

pub struct Session<B: AudioBackend> {
    board: Switchboard,
    engine: Engine<B>,
    refreshed: Option<Instant>,
    status: String,
    preset_file: Option<PathBuf>,
}

impl<B: AudioBackend> Session<B> {
    /// Plugs in the cables saved in `preset_file`, if there are any.
    pub fn new(backend: B, preset_file: Option<PathBuf>) -> Self {
        let mut session = Self {
            board: Switchboard::new(),
            engine: Engine::new(backend),
            refreshed: None,
            status: HINT.into(),
            preset_file,
        };
        session.look_for_devices();
        if session
            .preset_file
            .as_ref()
            .is_some_and(|file| file.exists())
        {
            session.load_preset();
        }
        session.sync();
        session
    }

    /// The devices, apps and cables to show.
    pub fn board(&self) -> &Switchboard {
        &self.board
    }

    pub fn preset_file(&self) -> Option<&Path> {
        self.preset_file.as_deref()
    }

    /// Updates the meters, and once a second the devices and apps.
    pub fn tick(&mut self) {
        // A slow tick can arrive slightly early, and must not wait for the next one.
        if self
            .refreshed
            .is_none_or(|t| t.elapsed() + FRAME >= REFRESH_EVERY)
        {
            self.look_for_devices();
        }
        self.sync();
    }

    pub fn refresh(&mut self) {
        if self.look_for_devices() {
            self.status = "Looked for devices and apps".into();
        }
        self.sync();
    }

    pub fn connect(&mut self, source: NodeId, dest: NodeId) {
        if self.board.connect(source, dest).is_ok() {
            self.status = format!("Patched {} to {}", self.name(source), self.name(dest));
        }
        self.sync();
    }

    /// Moves the end of a cable that is on `to`'s side of the patchbay to `to`.
    pub fn move_cable(&mut self, cable: CableId, to: NodeId) {
        match self.board.move_cable(cable, to) {
            Ok(moved) if moved != cable => {
                self.status = format!("Moved a cable to {}", self.name(to));
            }
            Err(ConnectError::AlreadyConnected(_)) => {
                self.status = format!("There is already a cable to {}", self.name(to));
            }
            _ => {}
        }
        self.sync();
    }

    pub fn unplug(&mut self, cable: CableId) {
        if self.board.disconnect(cable) {
            self.status = "Cable unplugged".into();
        }
        self.sync();
    }

    pub fn unplug_node(&mut self, node: NodeId) {
        let count = self.board.disconnect_node(node);
        if count > 0 {
            self.status = format!("Unplugged {count} cable(s)");
        }
        self.sync();
    }

    pub fn clear_cables(&mut self) {
        self.board.clear_cables();
        self.status = "Cleared all cables".into();
        self.sync();
    }

    pub fn toggle_mute(&mut self, cable: CableId) {
        self.board.toggle_mute(cable);
        if let Some(cable) = self.board.cable(cable) {
            let state = if cable.muted { "muted" } else { "unmuted" };
            self.status = format!("Cable {state}");
        }
        self.sync();
    }

    /// Adds `change` to a cable's gain, where 1.0 is 100%.
    pub fn change_gain(&mut self, cable: CableId, change: f32) {
        if let Some(gain) = self.board.cable(cable).map(|c| c.gain) {
            // Whole percentages, so that scrolling back up lands on exactly 100%.
            self.board
                .set_gain(cable, ((gain + change) * 100.0).round() / 100.0);
        }
        if let Some(cable) = self.board.cable(cable) {
            self.status = format!("Cable gain: {}", percent(cable));
        }
        self.sync();
    }

    pub fn save_preset(&mut self) {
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

    pub fn load_preset(&mut self) {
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
        self.sync();
    }

    /// The message at the bottom of the window. A problem with the sound comes first.
    pub fn status(&self) -> String {
        match self.engine.issues().first() {
            Some(Issue::StreamFailed { node, error }) => {
                format!("Could not open {}: {error}", self.name(*node))
            }
            Some(Issue::CannotSilenceApp { node, error }) => {
                format!("{} may be heard twice: {error}", self.name(*node))
            }
            None => self.status.clone(),
        }
    }

    pub fn counts(&self) -> String {
        format!(
            "{} cables, {} devices and apps",
            self.board.cables().len(),
            self.board.nodes().len()
        )
    }

    /// Asks the system for its devices and apps. Returns whether that worked.
    fn look_for_devices(&mut self) -> bool {
        self.refreshed = Some(Instant::now());
        match self.engine.refresh(&mut self.board) {
            Ok(()) => true,
            Err(error) => {
                self.status = format!("Could not list devices: {error}");
                false
            }
        }
    }

    /// Makes the audio match the cables, and reads the meters.
    fn sync(&mut self) {
        self.engine.sync(&mut self.board);
    }

    fn name(&self, id: NodeId) -> &str {
        self.board.node(id).map_or("a device", |n| &n.name)
    }
}

pub fn percent(cable: &Cable) -> String {
    format!("{:.0}%", cable.gain * 100.0)
}
