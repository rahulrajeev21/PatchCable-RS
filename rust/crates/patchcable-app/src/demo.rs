//! Made-up devices and apps. They run the real engine with generated sound, and play nothing.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use patchcable_core::backend::*;

const STEREO: AudioFormat = AudioFormat::new(48_000, 2);
const BLOCK: Duration = Duration::from_millis(10);

pub struct DemoBackend {
    started: Instant,
}

impl Default for DemoBackend {
    fn default() -> Self {
        Self {
            started: Instant::now(),
        }
    }
}

/// Stands in for the system's audio thread.
pub struct DemoStream {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl DemoStream {
    fn start(mut tick: impl FnMut(f32) + Send + 'static) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let thread = thread::spawn(move || {
            let started = Instant::now();
            while !stopped.load(Relaxed) {
                tick(started.elapsed().as_secs_f32());
                thread::sleep(BLOCK);
            }
        });
        Self {
            stop,
            thread: Some(thread),
        }
    }

    fn capture(speed: f32, format: AudioFormat, mut callback: CaptureCallback) -> Self {
        let mut block = vec![0.0; (format.sample_rate / 100 * format.channels) as usize];
        Self::start(move |time| {
            block.fill(level(time, speed));
            callback(&block, format);
        })
    }
}

impl Drop for DemoStream {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// A level that moves a little like speech or music.
fn level(time: f32, speed: f32) -> f32 {
    0.45 + 0.25 * (time * speed).sin() + 0.12 * (time * speed * 3.7).sin()
}

impl AudioBackend for DemoBackend {
    type Stream = DemoStream;

    fn endpoints(&mut self) -> Result<Vec<EndpointInfo>, BackendError> {
        use EndpointKind::*;
        let device = |id: &str, name: &str, kind, rate, channels, is_default| EndpointInfo {
            id: id.into(),
            name: name.into(),
            kind,
            format: AudioFormat::new(rate, channels),
            is_default,
        };
        Ok(vec![
            device(
                "mic",
                "Microphone (USB Audio)",
                HardwareInput,
                44_100,
                1,
                true,
            ),
            device(
                "cable-out",
                "CABLE Output (Virtual Cable)",
                VirtualInput,
                48_000,
                2,
                false,
            ),
            device(
                "headphones",
                "Kopfhörer (Écouteurs USB)",
                HardwareOutput,
                48_000,
                2,
                true,
            ),
            device(
                "speakers",
                "Speakers (HD Audio)",
                HardwareOutput,
                48_000,
                2,
                false,
            ),
            device(
                "cable-in",
                "CABLE Input (Virtual Cable)",
                VirtualOutput,
                48_000,
                2,
                false,
            ),
        ])
    }

    fn app_sessions(&mut self) -> Result<Vec<AppSessionInfo>, BackendError> {
        let time = self.started.elapsed().as_secs_f32();
        let app = |pid, name: &str, speed| AppSessionInfo {
            pid,
            name: name.into(),
            endpoint_id: "headphones".into(),
            peak_level: level(time, speed),
        };
        Ok(vec![
            app(14208, "Browser", 2.0),
            app(22840, "Music player", 3.1),
        ])
    }

    fn open_capture(
        &mut self,
        id: &str,
        callback: CaptureCallback,
    ) -> Result<DemoStream, BackendError> {
        let format = if id == "mic" {
            AudioFormat::new(44_100, 1)
        } else {
            STEREO
        };
        Ok(DemoStream::capture(1.3, format, callback))
    }

    fn open_app_capture(
        &mut self,
        _pid: u32,
        callback: CaptureCallback,
    ) -> Result<DemoStream, BackendError> {
        Ok(DemoStream::capture(2.0, STEREO, callback))
    }

    fn open_render(
        &mut self,
        _id: &str,
        mut callback: RenderCallback,
    ) -> Result<DemoStream, BackendError> {
        let mut block = vec![0.0; 960];
        Ok(DemoStream::start(move |_| callback(&mut block, STEREO)))
    }

    fn set_app_output(&mut self, _pid: u32, _output: &AppOutput) -> Result<(), BackendError> {
        Ok(())
    }

    fn restore_app_output(&mut self, _pid: u32) -> Result<(), BackendError> {
        Ok(())
    }
}
