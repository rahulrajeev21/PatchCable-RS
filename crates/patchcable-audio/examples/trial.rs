//! Checks capturing, silencing and playing on a real Mac. Run it with `scripts/macos-app.sh trial`.
//!
//! It plays a quiet tone with `afplay` and only captures that, so it does not touch other apps.

#[cfg(target_os = "macos")]
fn main() {
    match trial::run() {
        Ok(()) => println!("DONE"),
        Err(error) => println!("FAILED: {error}"),
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {
    println!("This only runs on macOS.");
}

#[cfg(target_os = "macos")]
mod trial {
    use std::error::Error;
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command};
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    use std::sync::{Arc, OnceLock};
    use std::thread::sleep;
    use std::time::{Duration, Instant};

    use patchcable_audio::macos::CoreAudioBackend;
    use patchcable_core::backend::*;
    use patchcable_core::engine::Engine;
    use patchcable_core::graph::Switchboard;
    use patchcable_core::mixer::peak;

    type Result<T> = std::result::Result<T, Box<dyn Error>>;
    const RATE: u32 = 16_000;
    const LEVEL: f32 = 0.05;

    /// Stops the tone when the trial ends, however it ends.
    struct Player(Child, PathBuf);

    impl Drop for Player {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
            let _ = std::fs::remove_file(&self.1);
        }
    }

    /// Plays silence, then a tone.
    fn play(name: &str, silence: u32, tone: u32) -> Result<Player> {
        let path: PathBuf = std::env::temp_dir().join(name);
        write_wav(&path, silence * RATE, tone * RATE)?;
        let child = Command::new("/usr/bin/afplay").arg(&path).spawn()?;
        Ok(Player(child, path))
    }

    fn write_wav(path: &Path, silence: u32, tone: u32) -> std::io::Result<()> {
        let samples = (0..silence + tone).map(|i| {
            let phase = f64::from(i) * 440.0 * std::f64::consts::TAU / f64::from(RATE);
            let level = if i < silence { 0.0 } else { LEVEL };
            (phase.sin() as f32 * level * 32767.0) as i16
        });
        let data: Vec<u8> = samples.flat_map(i16::to_le_bytes).collect();
        let size = data.len() as u32;
        let mut file = Vec::with_capacity(data.len() + 44);
        file.extend(b"RIFF");
        file.extend((size + 36).to_le_bytes());
        file.extend(b"WAVEfmt ");
        file.extend(16u32.to_le_bytes());
        file.extend([1u16, 1].map(u16::to_le_bytes).concat());
        file.extend([RATE, RATE * 2].map(u32::to_le_bytes).concat());
        file.extend([2u16, 16].map(u16::to_le_bytes).concat());
        file.extend(b"data");
        file.extend(size.to_le_bytes());
        file.extend(data);
        std::fs::write(path, file)
    }

    #[derive(Default)]
    struct Heard {
        blocks: AtomicU32,
        frames: AtomicU32,
        peak: AtomicU32,
        rate: AtomicU32,
        channels: AtomicU32,
        started: OnceLock<Instant>,
    }

    impl Heard {
        fn listen(self: &Arc<Self>) -> CaptureCallback {
            let heard = self.clone();
            Box::new(move |samples, format| {
                let level = peak(samples);
                heard.blocks.fetch_add(1, Relaxed);
                heard
                    .frames
                    .fetch_add(samples.len() as u32 / format.channels, Relaxed);
                heard.peak.fetch_max(level.to_bits(), Relaxed);
                heard.rate.store(format.sample_rate, Relaxed);
                heard.channels.store(format.channels, Relaxed);
                if level > 0.01 {
                    heard.started.get_or_init(Instant::now);
                }
            })
        }

        fn take_peak(&self) -> f32 {
            f32::from_bits(self.peak.swap(0, Relaxed))
        }
    }

    pub fn run() -> Result<()> {
        let mut backend = CoreAudioBackend::new();
        let endpoints = backend.endpoints()?;
        println!("## Devices");
        for e in &endpoints {
            let (rate, channels) = (e.format.sample_rate, e.format.channels);
            println!(
                "{:?} {:?} {rate} Hz {channels} ch default={}",
                e.kind, e.name, e.is_default
            );
        }
        println!("## Apps playing: {:?}", names(&mut backend)?);

        println!("## Capture and silence");
        let player = play("patchcable-trial-tone.wav", 0, 600)?;
        println!("tone on, heard directly");
        sleep(Duration::from_secs(2));
        println!(
            "the trial's own tone is listed as an app: {:?} (expected: no)",
            names(&mut backend)?
        );

        let heard = Arc::new(Heard::default());
        let opening = Instant::now();
        let capture = backend.open_process_capture(player.0.id(), heard.listen())?;
        println!(
            "capture opened in {:?}; tone should now be silent",
            opening.elapsed()
        );
        let waiting = Instant::now();
        while heard.take_peak() < LEVEL / 2.0 {
            if waiting.elapsed() > Duration::from_secs(300) {
                println!("{} blocks, all silent", heard.blocks.load(Relaxed));
                return Err(
                    "no sound captured in 5 minutes, so permission is probably missing".into(),
                );
            }
            sleep(Duration::from_millis(100));
        }
        println!("first sound after {:?}", waiting.elapsed());
        let (blocks, frames) = (heard.blocks.load(Relaxed), heard.frames.load(Relaxed));
        let since = Instant::now();
        sleep(Duration::from_secs(3));
        let blocks = heard.blocks.load(Relaxed) - blocks;
        let frames = heard.frames.load(Relaxed) - frames;
        println!(
            "{} Hz {} ch, {blocks} blocks of {}, measured {:.0} Hz, peak {:.4} (played at {LEVEL})",
            heard.rate.load(Relaxed),
            heard.channels.load(Relaxed),
            frames / blocks.max(1),
            f64::from(frames) / since.elapsed().as_secs_f64(),
            heard.take_peak(),
        );
        let closing = Instant::now();
        drop(capture);
        println!(
            "capture closed in {:?}; tone heard directly again",
            closing.elapsed()
        );
        sleep(Duration::from_secs(2));

        println!("## Engine: a cable from the tone to each output in turn");
        for output in endpoints
            .iter()
            .filter(|e| e.kind == EndpointKind::HardwareOutput)
        {
            println!("- {}", output.name);
            through_engine(&player, output)?;
        }
        drop(player);

        println!("## Delay");
        let output = endpoints
            .iter()
            .find(|e| {
                e.is_default
                    && matches!(
                        e.kind,
                        EndpointKind::HardwareOutput | EndpointKind::VirtualOutput
                    )
            })
            .ok_or("no default output")?;
        for _ in 0..3 {
            delay(output)?;
        }
        println!("apps playing at the end: {:?}", names(&mut backend)?);
        Ok(())
    }

    fn names(backend: &mut CoreAudioBackend) -> Result<Vec<String>> {
        // Each call returns what was read after the call before it.
        for _ in 0..3 {
            backend.endpoints()?;
            sleep(Duration::from_millis(300));
        }
        Ok(backend
            .app_sessions()?
            .into_iter()
            .map(|a| a.name)
            .collect())
    }

    /// A switchboard with a cable from the player to an output, and an engine.
    fn patch(
        player: &Player,
        output: &EndpointInfo,
    ) -> Result<(Switchboard, Engine<CoreAudioBackend>)> {
        let mut board = Switchboard::new();
        let app = board.upsert_app(&AppSessionInfo {
            pid: player.0.id(),
            name: "tone".into(),
            endpoint_id: String::new(),
            peak_level: 0.0,
        });
        let out = board.upsert_endpoint(output);
        board.connect(app, out).map_err(|e| format!("{e:?}"))?;
        let mut engine = Engine::new(CoreAudioBackend::new());
        engine.sync(&mut board);
        Ok((board, engine))
    }

    fn through_engine(player: &Player, output: &EndpointInfo) -> Result<()> {
        let (mut board, mut engine) = patch(player, output)?;
        if !engine.issues().is_empty() {
            println!("  could not patch: {:?}", engine.issues());
            return Ok(());
        }
        let cable = board.cables()[0].id;
        let mut level = |board: &mut Switchboard, what: &str| {
            for _ in 0..20 {
                sleep(Duration::from_millis(33));
                engine.sync(board);
            }
            let levels: Vec<f32> = board.nodes().iter().map(|n| n.peak_level).collect();
            println!("  {what}: tone {:.4}, output {:.4}", levels[0], levels[1]);
        };
        level(&mut board, "100%");
        board.set_gain(cable, 0.5);
        level(&mut board, "50%");
        board.toggle_mute(cable);
        level(&mut board, "muted");
        Ok(())
    }

    /// Captures the tone and PatchCable's own output, and compares when each starts.
    fn delay(output: &EndpointInfo) -> Result<()> {
        let player = play("patchcable-trial-delay.wav", 3, 2)?;
        sleep(Duration::from_millis(800));
        let (mut board, mut engine) = patch(&player, output)?;
        sleep(Duration::from_millis(200));
        let (before, after) = (Arc::new(Heard::default()), Arc::new(Heard::default()));
        let mut backend = CoreAudioBackend::new();
        let _before = backend.open_process_capture(player.0.id(), before.listen())?;
        let _after = backend.open_process_capture(std::process::id(), after.listen())?;
        for _ in 0..120 {
            sleep(Duration::from_millis(33));
            engine.sync(&mut board);
        }
        match (before.started.get(), after.started.get()) {
            (Some(a), Some(b)) => println!("PatchCable adds {:?}", b.duration_since(*a)),
            (a, b) => println!("not measured: tone {}, output {}", a.is_some(), b.is_some()),
        }
        Ok(())
    }
}
