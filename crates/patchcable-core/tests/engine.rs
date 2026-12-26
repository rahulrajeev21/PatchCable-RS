use std::cell::RefCell;
use std::rc::Rc;

use patchcable_core::backend::*;
use patchcable_core::engine::{Engine, Issue};
use patchcable_core::graph::{CableId, NodeId, NodeSide, Switchboard};

enum Callback {
    Capture(CaptureCallback),
    Render(RenderCallback),
}

struct OpenStream {
    serial: u32,
    /// A device id, or `pid:<number>`.
    target: String,
    callback: Callback,
}

#[derive(Default)]
struct System {
    endpoints: Vec<EndpointInfo>,
    apps: Vec<AppSessionInfo>,
    streams: Vec<OpenStream>,
    opened: u32,
    outputs: Vec<(u32, AppOutput)>,
    restored: Vec<u32>,
    broken: Vec<String>,
    cannot_silence: bool,
}

#[derive(Clone, Default)]
struct Mock(Rc<RefCell<System>>);

struct MockStream(Rc<RefCell<System>>, u32);

impl Drop for MockStream {
    fn drop(&mut self) {
        self.0.borrow_mut().streams.retain(|s| s.serial != self.1);
    }
}

impl Mock {
    fn open(&self, target: String, callback: Callback) -> Result<MockStream, BackendError> {
        let mut sys = self.0.borrow_mut();
        if sys.broken.contains(&target) {
            return Err(BackendError("broken".into()));
        }
        sys.opened += 1;
        let serial = sys.opened;
        sys.streams.push(OpenStream {
            serial,
            target,
            callback,
        });
        Ok(MockStream(self.0.clone(), serial))
    }

    fn capture(&self, target: &str, samples: &[f32], format: AudioFormat) {
        let mut sys = self.0.borrow_mut();
        let stream = sys.streams.iter_mut().find(|s| s.target == target).unwrap();
        let Callback::Capture(callback) = &mut stream.callback else {
            panic!("not a capture stream")
        };
        callback(samples, format);
    }

    fn render(&self, target: &str, frames: usize, format: AudioFormat) -> Vec<f32> {
        let mut out = vec![9.0; frames * format.channels as usize];
        let mut sys = self.0.borrow_mut();
        let stream = sys.streams.iter_mut().find(|s| s.target == target).unwrap();
        let Callback::Render(callback) = &mut stream.callback else {
            panic!("not a render stream")
        };
        callback(&mut out, format);
        out
    }

    /// The open streams, as (target, serial number).
    fn streams(&self) -> Vec<(String, u32)> {
        let sys = self.0.borrow();
        let mut open: Vec<_> = sys
            .streams
            .iter()
            .map(|s| (s.target.clone(), s.serial))
            .collect();
        open.sort();
        open
    }

    fn targets(&self) -> Vec<String> {
        self.streams().into_iter().map(|s| s.0).collect()
    }

    fn outputs(&self) -> Vec<(u32, AppOutput)> {
        self.0.borrow().outputs.clone()
    }
}

impl AudioBackend for Mock {
    type Stream = MockStream;

    fn endpoints(&mut self) -> Result<Vec<EndpointInfo>, BackendError> {
        Ok(self.0.borrow().endpoints.clone())
    }
    fn app_sessions(&mut self) -> Result<Vec<AppSessionInfo>, BackendError> {
        Ok(self.0.borrow().apps.clone())
    }
    fn open_capture(&mut self, id: &str, cb: CaptureCallback) -> Result<MockStream, BackendError> {
        self.open(id.into(), Callback::Capture(cb))
    }
    fn open_app_capture(
        &mut self,
        pid: u32,
        cb: CaptureCallback,
    ) -> Result<MockStream, BackendError> {
        self.open(format!("pid:{pid}"), Callback::Capture(cb))
    }
    fn open_render(&mut self, id: &str, cb: RenderCallback) -> Result<MockStream, BackendError> {
        self.open(id.into(), Callback::Render(cb))
    }
    fn set_app_output(&mut self, pid: u32, output: &AppOutput) -> Result<(), BackendError> {
        let mut sys = self.0.borrow_mut();
        if sys.cannot_silence && *output == AppOutput::Silenced {
            return Err(BackendError("unsupported".into()));
        }
        sys.outputs.push((pid, output.clone()));
        Ok(())
    }
    fn restore_app_output(&mut self, pid: u32) -> Result<(), BackendError> {
        self.0.borrow_mut().restored.push(pid);
        Ok(())
    }
}

struct Rig {
    mock: Mock,
    engine: Engine<Mock>,
    board: Switchboard,
}

const MONO_44: AudioFormat = AudioFormat::new(44_100, 1);
const STEREO: AudioFormat = AudioFormat::new(48_000, 2);

impl Rig {
    fn new() -> Self {
        let mock = Mock::default();
        let device = |id: &str, kind| EndpointInfo {
            id: id.into(),
            name: id.into(),
            kind,
            format: STEREO,
            is_default: false,
        };
        let app = |pid, name: &str| AppSessionInfo {
            pid,
            name: name.into(),
            endpoint_id: "speakers".into(),
            peak_level: 0.0,
        };
        {
            let mut sys = mock.0.borrow_mut();
            sys.endpoints = vec![
                device("mic", EndpointKind::HardwareInput),
                device("line", EndpointKind::HardwareInput),
                device("speakers", EndpointKind::HardwareOutput),
                device("headphones", EndpointKind::HardwareOutput),
                device("vb-cable", EndpointKind::VirtualOutput),
            ];
            sys.apps = vec![app(4000, "chrome"), app(5000, "vlc")];
        }
        let mut rig = Self {
            engine: Engine::new(mock.clone()),
            mock,
            board: Switchboard::new(),
        };
        rig.engine.refresh(&mut rig.board).unwrap();
        rig.engine.sync(&mut rig.board);
        rig
    }

    fn node(&self, name: &str) -> NodeId {
        let source = self.board.node_by_name(name, NodeSide::Source);
        source
            .or_else(|| self.board.node_by_name(name, NodeSide::Destination))
            .unwrap()
            .id
    }

    fn plug(&mut self, source: &str, dest: &str) -> CableId {
        let id = self
            .board
            .connect(self.node(source), self.node(dest))
            .unwrap();
        self.sync();
        id
    }

    fn sync(&mut self) {
        self.engine.sync(&mut self.board);
    }
}

#[test]
fn mic_to_headphones() {
    let mut rig = Rig::new();
    rig.plug("mic", "headphones");
    assert_eq!(rig.mock.targets(), ["headphones", "mic"]);

    rig.mock.capture("mic", &[0.6; 441], MONO_44);
    let out = rig.mock.render("headphones", 470, STEREO);
    assert!(out.iter().all(|s| (s - 0.6).abs() < 0.01));

    rig.sync();
    for name in ["mic", "headphones"] {
        let level = rig.board.node(rig.node(name)).unwrap().peak_level;
        assert!((level - 0.6).abs() < 0.01, "{name} meter shows {level}");
    }
}

#[test]
fn meters_go_to_zero_when_unplugged() {
    let mut rig = Rig::new();
    let cable = rig.plug("mic", "headphones");
    rig.mock.capture("mic", &[0.6; 441], MONO_44);
    rig.mock.render("headphones", 470, STEREO);
    rig.sync();

    rig.board.disconnect(cable);
    rig.sync();
    for name in ["mic", "headphones"] {
        let level = rig.board.node(rig.node(name)).unwrap().peak_level;
        assert_eq!(level, 0.0, "{name}");
    }
}

#[test]
fn silent_chrome_to_obs_and_vlc_to_speakers() {
    let mut rig = Rig::new();
    rig.plug("vlc", "speakers");
    rig.plug("chrome", "headphones");
    rig.plug("chrome", "vb-cable");

    let outputs = rig.mock.outputs();
    assert!(outputs.contains(&(5000, AppOutput::Device("speakers".into()))));
    assert_eq!(
        outputs.last(),
        Some(&(4000, AppOutput::Device("vb-cable".into())))
    );
    assert_eq!(rig.mock.targets(), ["headphones", "pid:4000"]);
}

/// Other audio must keep playing through all of these.
#[test]
fn changes_do_not_reopen_other_streams() {
    let mut rig = Rig::new();
    let cable = rig.plug("mic", "headphones");
    let before = rig.mock.streams();

    rig.board.set_gain(cable, 0.5);
    rig.sync();
    rig.board.toggle_mute(cable);
    rig.sync();
    rig.board.toggle_mute(cable);
    rig.sync();
    rig.mock.0.borrow_mut().apps.push(AppSessionInfo {
        pid: 6000,
        name: "game".into(),
        endpoint_id: "speakers".into(),
        peak_level: 0.0,
    });
    rig.engine.refresh(&mut rig.board).unwrap();
    rig.sync();
    assert_eq!(rig.mock.streams(), before);

    // The gain change fades in over the first block.
    rig.mock.capture("mic", &[0.4; 960], STEREO);
    rig.mock.render("headphones", 480, STEREO);

    // Share both streams with other cables, then unplug those again.
    let second = rig.plug("mic", "speakers");
    let third = rig.plug("line", "headphones");
    assert!(before.iter().all(|s| rig.mock.streams().contains(s)));
    rig.mock.capture("mic", &[0.4; 960], STEREO);
    rig.mock.capture("line", &[0.3; 960], STEREO);
    assert!((rig.mock.render("headphones", 480, STEREO)[900] - 0.5).abs() < 1e-6);
    assert!((rig.mock.render("speakers", 480, STEREO)[900] - 0.4).abs() < 1e-6);

    rig.board.disconnect(second);
    rig.board.disconnect(third);
    rig.sync();
    assert_eq!(rig.mock.streams(), before);
    rig.mock.capture("mic", &[0.4; 960], STEREO);
    assert!((rig.mock.render("headphones", 480, STEREO)[900] - 0.2).abs() < 1e-6);
}

/// Otherwise the app would still be heard through its own output.
#[test]
fn muted_or_adjusted_app_is_silenced() {
    let mut rig = Rig::new();
    let cable = rig.plug("vlc", "speakers");
    assert!(rig.mock.targets().is_empty());

    rig.board.toggle_mute(cable);
    rig.sync();
    assert_eq!(
        rig.mock.outputs().last(),
        Some(&(5000, AppOutput::Silenced))
    );
    rig.mock.capture("pid:5000", &[0.5; 960], STEREO);
    assert!(
        rig.mock
            .render("speakers", 480, STEREO)
            .iter()
            .all(|s| *s == 0.0)
    );

    rig.board.toggle_mute(cable);
    rig.board.set_gain(cable, 0.5);
    rig.sync();
    assert_eq!(
        rig.mock.outputs().last(),
        Some(&(5000, AppOutput::Silenced))
    );

    rig.board.set_gain(cable, 1.0);
    rig.sync();
    let direct = AppOutput::Device("speakers".into());
    assert_eq!(rig.mock.outputs().last(), Some(&(5000, direct)));
    assert!(rig.mock.targets().is_empty());
}

#[test]
fn reports_an_app_that_cannot_be_silenced() {
    let mut rig = Rig::new();
    rig.mock.0.borrow_mut().cannot_silence = true;
    let cable = rig.plug("vlc", "speakers");
    assert!(rig.engine.issues().is_empty());
    rig.board.set_gain(cable, 0.5);
    rig.sync();
    assert!(matches!(
        rig.engine.issues(),
        [Issue::CannotSilenceApp { .. }]
    ));
}

#[test]
fn app_output_is_restored() {
    let mut rig = Rig::new();
    let cable = rig.plug("vlc", "headphones");
    rig.plug("chrome", "headphones");
    rig.board.disconnect(cable);
    rig.sync();
    assert_eq!(rig.mock.0.borrow().restored, [5000]);

    let mock = rig.mock.clone();
    drop(rig);
    assert_eq!(mock.0.borrow().restored, [5000, 4000]);
    assert!(mock.streams().is_empty());
}

#[test]
fn a_failed_stream_does_not_stop_the_others() {
    let mut rig = Rig::new();
    rig.mock.0.borrow_mut().broken = vec!["mic".into()];
    rig.plug("mic", "speakers");
    rig.plug("line", "headphones");
    assert_eq!(rig.mock.targets(), ["headphones", "line"]);
    assert!(matches!(rig.engine.issues(), [Issue::StreamFailed { .. }]));

    rig.mock.0.borrow_mut().broken.clear();
    let cable = rig.board.cables()[1].id;
    rig.board.set_gain(cable, 0.9);
    rig.sync();
    assert_eq!(
        rig.mock.targets(),
        ["headphones", "line", "mic", "speakers"]
    );
    assert!(rig.engine.issues().is_empty());
}

/// If an output stops calling back, its queue fills up. It should be reopened and work again.
#[test]
fn a_stalled_output_is_reopened() {
    let mut rig = Rig::new();
    rig.plug("mic", "headphones");
    let first = rig.mock.streams();
    for _ in 0..600 {
        let cable = rig.plug("line", "headphones");
        rig.board.disconnect(cable);
        rig.sync();
        // The mic keeps running.
        rig.mock.capture("mic", &[0.4; 2], STEREO);
    }
    rig.sync();
    assert_ne!(rig.mock.streams(), first);
    assert_eq!(rig.mock.targets(), ["headphones", "mic"]);
    rig.mock.capture("mic", &[0.4; 960], STEREO);
    let out = rig.mock.render("headphones", 480, STEREO);
    assert!((out[900] - 0.4).abs() < 1e-6);
}

#[test]
fn a_moved_cable_plays_on_the_new_device() {
    let mut rig = Rig::new();
    let cable = rig.plug("mic", "speakers");
    let headphones = rig.node("headphones");
    rig.board.move_cable(cable, headphones).unwrap();
    rig.sync();
    assert_eq!(rig.mock.targets(), ["headphones", "mic"]);

    rig.mock.capture("mic", &[0.6; 441], MONO_44);
    let out = rig.mock.render("headphones", 470, STEREO);
    assert!(out.iter().all(|s| (s - 0.6).abs() < 0.01));
}

#[test]
fn moving_an_apps_cable_changes_its_device() {
    let mut rig = Rig::new();
    let cable = rig.plug("chrome", "speakers");
    let headphones = rig.node("headphones");
    rig.board.move_cable(cable, headphones).unwrap();
    rig.sync();
    let device = |id: &str| (4000, AppOutput::Device(id.into()));
    assert_eq!(
        rig.mock.outputs(),
        [device("speakers"), device("headphones")]
    );
    assert!(rig.mock.0.borrow().restored.is_empty());
}
