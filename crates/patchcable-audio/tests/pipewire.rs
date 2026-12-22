//! Runs against a private copy of PipeWire. Start it with `scripts/linux-trial.sh`, not with `cargo test`.
#![cfg(target_os = "linux")]

use std::f32::consts::TAU;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::channel;
use std::thread::sleep;
use std::time::{Duration, Instant};
use std::{env, fs};

use patchcable_audio::linux::PipeWireBackend;
use patchcable_core::backend::*;
use patchcable_core::engine::Engine;
use patchcable_core::graph::{NodeId, NodeKind, Switchboard};

const LEVEL: f32 = 0.25;

/// A program that stops at the end of its test.
struct Program(Child);

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start(program: &str, args: &[&str]) -> Program {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    Program(command.spawn().expect(program))
}

fn output(program: &str, args: &[&str]) -> String {
    let output = Command::new(program).args(args).output().expect(program);
    String::from_utf8(output.stdout).unwrap()
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < Duration::from_secs(8), "waited: {what}");
        sleep(Duration::from_millis(50));
    }
}

fn folder() -> PathBuf {
    env::var_os("PATCHCABLE_TRIAL")
        .expect("Run this with scripts/linux-trial.sh")
        .into()
}

/// PipeWire with two outputs, `speakers` and `headphones`, and an input, `mic`.
struct Server {
    programs: Vec<Program>,
    speakers: String,
}

impl Server {
    fn start() -> Self {
        let mut server = Self {
            programs: Vec::new(),
            speakers: String::new(),
        };
        server.run();
        server
    }

    fn run(&mut self) {
        self.programs.push(start("pipewire", &[]));
        wait_until("PipeWire", || !output("pw-cli", &["info", "0"]).is_empty());
        self.programs.push(start("wireplumber", &[]));
        self.programs.push(start("pipewire-pulse", &[]));
        wait_until("PulseAudio server", || {
            output("pactl", &["info"]).contains("PipeWire")
        });
        self.speakers = add_device("speakers", "Audio/Sink", "front-left,front-right");
        add_device("headphones", "Audio/Sink", "front-left,front-right");
        add_device("mic", "Audio/Source/Virtual", "mono");
        output("pactl", &["set-default-sink", "speakers"]);
    }

    fn stop(&mut self) {
        while self.programs.pop().is_some() {}
    }
}

/// Returns the number that `remove_device` needs.
fn add_device(name: &str, class: &str, channels: &str) -> String {
    let number = output(
        "pactl",
        &[
            "load-module",
            "module-null-sink",
            &format!("sink_name={name}"),
            &format!("sink_properties=node.description={name}"),
            &format!("media.class={class}"),
            &format!("channel_map={channels}"),
        ],
    );
    number.trim().into()
}

fn remove_device(number: &str) {
    output("pactl", &["unload-module", number]);
}

/// A minute of a tone, as a sound file.
fn tone(frequency: u32) -> PathBuf {
    let path = folder().join(format!("{frequency}.wav"));
    let samples = (0..48_000 * 60).flat_map(|i| {
        let time = f64::from(i) / 48_000.0;
        let turn = (time * f64::from(frequency)).fract() as f32;
        let sample = ((turn * TAU).sin() * LEVEL * 32_767.0) as i16;
        [sample, sample]
    });
    let data: Vec<u8> = samples.flat_map(i16::to_le_bytes).collect();
    let mut file = b"RIFF".to_vec();
    file.extend((36 + data.len() as u32).to_le_bytes());
    file.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    file.extend(48_000u32.to_le_bytes());
    file.extend((48_000u32 * 4).to_le_bytes());
    file.extend(b"\x04\0\x10\0data");
    file.extend((data.len() as u32).to_le_bytes());
    file.extend(data);
    fs::write(&path, file).unwrap();
    path
}

/// How loud a tone is in some mono samples: 0.25 for a tone from `tone`. It looks at 50 ms at a time, because a link may
/// play slightly faster or slower for a while.
fn loudness(samples: &[f32], frequency: u32) -> f32 {
    let pieces = samples.chunks_exact(2400);
    let count = pieces.len() as f32;
    let loudness = pieces.map(|piece| {
        let (mut x, mut y) = (0.0, 0.0);
        for (i, sample) in piece.iter().enumerate() {
            let angle = (i as f32 * frequency as f32 / 48_000.0).fract() * TAU;
            x += sample * angle.cos();
            y += sample * angle.sin();
        }
        x.hypot(y) * 2.0 / piece.len() as f32
    });
    loudness.sum::<f32>() / count
}

/// Records what an output plays now, with PipeWire's own recorder.
fn listen(device: &str) -> Vec<f32> {
    let path = folder().join("heard.wav");
    let _ = fs::remove_file(&path);
    let recorder = start(
        "pw-record",
        &[
            "-P",
            "{ stream.capture.sink=true }",
            "--target",
            device,
            "--rate=48000",
            "--channels=1",
            "--format=f32",
            path.to_str().unwrap(),
        ],
    );
    sleep(Duration::from_millis(1200));
    output("kill", &["-INT", &recorder.0.id().to_string()]);
    sleep(Duration::from_millis(100));
    drop(recorder);
    let file = fs::read(&path).unwrap();
    let start = file.windows(4).position(|w| w == b"data").unwrap() + 8;
    let (samples, _) = file[start..].as_chunks::<4>();
    let samples: Vec<f32> = samples.iter().map(|b| f32::from_le_bytes(*b)).collect();
    assert!(samples.len() > 24_000, "recorded {}", samples.len());
    samples[samples.len() - 24_000..].to_vec()
}

/// Listens again if needed, because an app that has just been moved can need a moment.
#[track_caller]
fn assert_heard(device: &str, frequency: u32, expected: f32) {
    let mut heard = 0.0;
    for _ in 0..3 {
        heard = loudness(&listen(device), frequency);
        if (heard - expected).abs() < 0.02 {
            return;
        }
    }
    panic!("{frequency} Hz on {device}: {heard}, not {expected}");
}

fn play(file: &Path) -> Program {
    start("pw-play", &[file.to_str().unwrap()])
}

struct Patchbay {
    board: Switchboard,
    engine: Engine<PipeWireBackend>,
}

impl Patchbay {
    fn new() -> Self {
        Self {
            board: Switchboard::new(),
            engine: Engine::new(PipeWireBackend::new()),
        }
    }

    fn find(&mut self, what: &str, matches: impl Fn(NodeKind, &str, u32) -> bool) -> NodeId {
        let mut found = None;
        wait_until(what, || {
            let _ = self.engine.refresh(&mut self.board);
            let mut nodes = self.board.nodes().iter();
            found = nodes
                .find(|n| matches(n.kind, &n.name, n.pid))
                .map(|n| n.id);
            found.is_some()
        });
        found.unwrap()
    }

    fn device(&mut self, name: &str) -> NodeId {
        self.find(name, |kind, n, _| kind != NodeKind::AppOutput && n == name)
    }

    fn app(&mut self, pid: u32) -> NodeId {
        self.find("app", |kind, _, p| kind == NodeKind::AppOutput && p == pid)
    }

    fn sync(&mut self) {
        self.engine.sync(&mut self.board);
        assert_eq!(self.engine.issues(), []);
    }
}

fn silence_exists() -> bool {
    output("pw-cli", &["ls", "Node"]).contains("patchcable-silence")
}

#[test]
#[ignore = "needs scripts/linux-trial.sh"]
fn lists_devices_and_apps() {
    let _server = Server::start();
    output("pactl", &["set-default-source", "mic"]);
    sleep(Duration::from_millis(200));
    let mut backend = PipeWireBackend::new();
    let mut endpoints = backend.endpoints().unwrap();
    endpoints.sort_by(|a, b| a.id.cmp(&b.id));
    let found: Vec<_> = endpoints
        .iter()
        .map(|e| (e.id.as_str(), e.kind, e.format.channels, e.is_default))
        .collect();
    let expected = [
        ("headphones", EndpointKind::VirtualOutput, 2, false),
        ("mic", EndpointKind::VirtualInput, 1, true),
        ("speakers", EndpointKind::VirtualOutput, 2, true),
    ];
    assert_eq!(found, expected);

    let player = play(&tone(440));
    let pid = player.0.id();
    let apps = |backend: &mut PipeWireBackend| {
        backend.endpoints().unwrap();
        backend.app_sessions().unwrap()
    };
    wait_until("the player", || !apps(&mut backend).is_empty());
    let found = apps(&mut backend);
    assert_eq!((found.len(), found[0].pid), (1, pid));
    assert_eq!(found[0].name, "pw-play");
    drop(player);
    wait_until("the player to go", || apps(&mut backend).is_empty());
}

#[test]
#[ignore = "needs scripts/linux-trial.sh"]
fn an_app_plays_only_where_it_is_plugged_in() {
    let _server = Server::start();
    let player = play(&tone(440));
    assert_heard("speakers", 440, LEVEL);
    let microphone = output("pactl", &["get-default-source"]);

    let mut patchbay = Patchbay::new();
    let app = patchbay.app(player.0.id());
    let headphones = patchbay.device("headphones");
    let cable = patchbay.board.connect(app, headphones).unwrap();
    patchbay.sync();
    assert_heard("headphones", 440, LEVEL);
    assert_heard("speakers", 440, 0.0);
    // The silent output must not take over from a microphone.
    assert_eq!(output("pactl", &["get-default-source"]), microphone);

    patchbay.board.set_gain(cable, 0.5);
    patchbay.sync();
    assert_heard("headphones", 440, LEVEL / 2.0);
    patchbay.board.toggle_mute(cable);
    patchbay.sync();
    assert_heard("headphones", 440, 0.0);
    assert_heard("speakers", 440, 0.0);

    patchbay.board.disconnect(cable);
    patchbay.sync();
    assert_heard("speakers", 440, LEVEL);
    assert!(!silence_exists());

    patchbay.board.connect(app, headphones).unwrap();
    patchbay.sync();
    assert_heard("speakers", 440, 0.0);
    drop(patchbay);
    assert!(!silence_exists());
    assert_heard("speakers", 440, LEVEL);
    assert_heard("headphones", 440, 0.0);
}

/// Browsers open a stream for each video.
#[test]
#[ignore = "needs scripts/linux-trial.sh"]
fn new_streams_of_an_app_are_plugged_in_too() {
    let _server = Server::start();
    // Two players that say they are the same app.
    let app = "{ application.process.id=4000001 application.name=Browser }";
    let play = |file: &Path| start("pw-play", &["-P", app, file.to_str().unwrap()]);
    let first = play(&tone(440));

    let mut patchbay = Patchbay::new();
    let browser = patchbay.app(4_000_001);
    let headphones = patchbay.device("headphones");
    patchbay.board.connect(browser, headphones).unwrap();
    patchbay.sync();
    assert_heard("headphones", 440, LEVEL);

    let _second = play(&tone(1000));
    sleep(Duration::from_millis(500));
    assert_heard("headphones", 1000, LEVEL);
    assert_heard("headphones", 440, LEVEL);
    assert_heard("speakers", 1000, 0.0);

    drop(first);
    assert_heard("headphones", 1000, LEVEL);
    assert_heard("headphones", 440, 0.0);
}

#[test]
#[ignore = "needs scripts/linux-trial.sh"]
fn an_app_goes_back_to_the_output_chosen_for_it() {
    let _server = Server::start();
    let player = start("paplay", &[tone(440).to_str().unwrap()]);
    assert_heard("speakers", 440, LEVEL);
    // Chosen in a volume control.
    let input = output("pactl", &["list", "short", "sink-inputs"]);
    let input = input.split_whitespace().next().unwrap();
    // PipeWire's PulseAudio server sometimes ignores this and still reports success.
    wait_until("the move", || {
        output("pactl", &["move-sink-input", input, "headphones"]);
        output("pw-metadata", &[]).contains("target.object")
    });
    assert_heard("headphones", 440, LEVEL);

    let mut patchbay = Patchbay::new();
    let app = patchbay.app(player.0.id());
    let speakers = patchbay.device("speakers");
    let cable = patchbay.board.connect(app, speakers).unwrap();
    patchbay.sync();
    assert_heard("speakers", 440, LEVEL);
    assert_heard("headphones", 440, 0.0);
    patchbay.board.disconnect(cable);
    patchbay.sync();
    assert_heard("headphones", 440, LEVEL);
    assert_heard("speakers", 440, 0.0);
}

#[test]
#[ignore = "needs scripts/linux-trial.sh"]
fn a_microphone_reaches_both_sides_of_an_output() {
    let _server = Server::start();
    let _voice = start(
        "pw-play",
        &[
            "-P",
            "{ node.name=voice }",
            "--target=0",
            tone(440).to_str().unwrap(),
        ],
    );
    // The made-up microphone hears what is linked to it.
    wait_until("the voice", || {
        output("pw-link", &["voice:output_FL", "mic:input_MONO"]);
        output("pw-link", &["--links"]).contains("voice:output_FL")
    });
    let mut patchbay = Patchbay::new();
    let (mic, speakers) = (patchbay.device("mic"), patchbay.device("speakers"));
    patchbay.board.connect(mic, speakers).unwrap();
    patchbay.sync();
    assert_heard("speakers", 440, LEVEL);
}

#[test]
#[ignore = "needs scripts/linux-trial.sh"]
fn cables_come_back_when_pipewire_restarts() {
    let mut server = Server::start();
    let (sender, played) = channel();
    let mut backend = PipeWireBackend::new();
    wait_until("PipeWire", || backend.endpoints().is_ok());
    let mut phase = 0.0f32;
    let render = Box::new(move |out: &mut [f32], format: AudioFormat| {
        for frame in out.chunks_mut(format.channels as usize) {
            phase = (phase + 440.0 / format.sample_rate as f32).fract();
            frame.fill((phase * TAU).sin() * LEVEL);
        }
        let _ = sender.send(());
    });
    let stream = backend.open_render("speakers", render).unwrap();
    assert_heard("speakers", 440, LEVEL);

    server.stop();
    wait_until("PipeWire to go", || backend.endpoints().is_err());
    server.run();
    wait_until("PipeWire", || backend.endpoints().is_ok());
    assert_heard("speakers", 440, LEVEL);

    // The device comes back under the same name.
    remove_device(&server.speakers);
    wait_until("the speakers to go", || {
        backend
            .endpoints()
            .unwrap()
            .iter()
            .all(|e| e.id != "speakers")
    });
    add_device("speakers", "Audio/Sink", "front-left,front-right");
    assert_heard("speakers", 440, LEVEL);

    drop(stream);
    while played.try_recv().is_ok() {}
    sleep(Duration::from_millis(200));
    assert!(played.try_recv().is_err());
}
