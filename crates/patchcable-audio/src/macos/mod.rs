//! Core Audio, for macOS 14.4 and later.
//!
//! Core Audio calls can block for as long as the permission prompt is open, or while a Bluetooth device wakes up.
//! They all run on one worker thread. The main thread waits a moment for each answer, then carries on without it.

mod processes;
mod property;
mod stream;
mod system;
mod tap;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::thread;
use std::time::{Duration, Instant};

use patchcable_core::backend::*;

use self::stream::{Callback, SharedCallback};
use self::system::{System, Target};
use crate::gate::Gate;

/// How long the main thread waits for an answer.
const PATIENCE: Duration = Duration::from_secs(1);
/// An open that took this long was held up by the permission prompt, and its stream may not work.
const HELD_UP: Duration = Duration::from_secs(5);

type Devices = (Vec<EndpointInfo>, Vec<AppSessionInfo>);

enum Request {
    Refresh(Sender<Devices>),
    Open {
        id: u64,
        target: Target,
        callback: SharedCallback,
        opened: Sender<Result<(), BackendError>>,
    },
    Close(u64, Sender<()>),
}

/// Core Audio. Apps are captured with process taps, which need the user's permission.
///
/// macOS has no public way to send another app to a different output. Capturing an app silences it instead, and the
/// engine plays its sound on the chosen outputs.
pub struct CoreAudioBackend {
    worker: Worker,
    /// The last answer.
    devices: Devices,
    /// The next answer, once the worker has it.
    refresh: Option<Receiver<Devices>>,
    next_id: u64,
}

/// An open stream. Dropping it stops the callback at once, even if Core Audio takes longer.
pub struct Stream {
    id: u64,
    callback: SharedCallback,
    worker: Worker,
}

#[derive(Clone)]
struct Worker {
    requests: Sender<Request>,
    /// Set when an answer was late, and cleared when the worker finishes something.
    held_up: Arc<AtomicBool>,
}

impl Worker {
    fn start() -> Self {
        let (requests, received) = channel();
        let held_up = Arc::new(AtomicBool::new(false));
        let worker_held_up = held_up.clone();
        thread::spawn(move || work(&received, &worker_held_up));
        Self { requests, held_up }
    }

    /// Fails only if the worker has crashed.
    fn send(&self, request: Request) -> Result<(), BackendError> {
        self.requests.send(request).map_err(|_| stopped())
    }

    /// Waits for an answer, and returns `None` if it is late. While the worker is known to be held up, this does
    /// not wait at all, so that the window stays responsive.
    fn wait<T>(&self, answer: &Receiver<T>) -> Result<Option<T>, BackendError> {
        let held_up = self.held_up.load(Relaxed);
        let patience = if held_up { Duration::ZERO } else { PATIENCE };
        match answer.recv_timeout(patience) {
            Ok(answer) => Ok(Some(answer)),
            Err(RecvTimeoutError::Timeout) => {
                self.held_up.store(true, Relaxed);
                Ok(None)
            }
            Err(RecvTimeoutError::Disconnected) => Err(stopped()),
        }
    }
}

fn stopped() -> BackendError {
    BackendError("The audio thread has stopped".into())
}

fn work(requests: &Receiver<Request>, held_up: &AtomicBool) {
    let mut system = System::default();
    let mut streams = BTreeMap::new();
    for request in requests {
        // The main thread may have stopped waiting, so a failed reply is fine.
        match request {
            Request::Refresh(reply) => {
                let _ = reply.send((system.endpoints(), system.app_sessions()));
            }
            Request::Open {
                id,
                target,
                callback,
                opened,
            } => {
                let result = open(&mut system, &target, &callback);
                let _ = opened.send(result.map(|stream| {
                    streams.insert(id, stream);
                }));
            }
            Request::Close(id, reply) => {
                streams.remove(&id);
                let _ = reply.send(());
            }
        }
        held_up.store(false, Relaxed);
    }
}

/// Opens a stream, and opens it again if the permission prompt held it up.
fn open(
    system: &mut System,
    target: &Target,
    callback: &SharedCallback,
) -> Result<stream::Stream, BackendError> {
    loop {
        let started = Instant::now();
        let result = system.open(target, callback.clone());
        if started.elapsed() < HELD_UP || !callback.is_open() {
            return result;
        }
    }
}

impl Default for CoreAudioBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl CoreAudioBackend {
    pub fn new() -> Self {
        Self {
            worker: Worker::start(),
            devices: Devices::default(),
            refresh: None,
            next_id: 0,
        }
    }

    /// Captures one process, without the rest of its app.
    pub fn open_process_capture(
        &mut self,
        pid: u32,
        callback: CaptureCallback,
    ) -> Result<Stream, BackendError> {
        self.open(Target::Process(pid), Callback::Capture(callback))
    }

    /// Returns a stream that is still opening if that takes too long. A failure after that is not reported.
    fn open(&mut self, target: Target, callback: Callback) -> Result<Stream, BackendError> {
        self.next_id += 1;
        let (opened, result) = channel();
        // Created first, so that an early return closes it.
        let stream = Stream {
            id: self.next_id,
            callback: Arc::new(Gate::new(callback)),
            worker: self.worker.clone(),
        };
        self.worker.send(Request::Open {
            id: stream.id,
            target,
            callback: stream.callback.clone(),
            opened,
        })?;
        match self.worker.wait(&result)? {
            Some(Err(error)) => Err(error),
            Some(Ok(())) | None => Ok(stream),
        }
    }

    /// Takes the latest answer and asks for the next one. Reading the devices can take long enough to make the window
    /// stutter, so only the first call waits.
    fn update_devices(&mut self) -> Result<(), BackendError> {
        let first = self.refresh.is_none();
        let answer = match self.refresh.take() {
            Some(answer) => answer,
            None => self.request_devices()?,
        };
        let devices = if first {
            self.worker.wait(&answer)?
        } else {
            match answer.try_recv() {
                Ok(devices) => Some(devices),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => return Err(stopped()),
            }
        };
        self.refresh = Some(match devices {
            Some(devices) => {
                self.devices = devices;
                self.request_devices()?
            }
            None => answer,
        });
        Ok(())
    }

    fn request_devices(&self) -> Result<Receiver<Devices>, BackendError> {
        let (reply, answer) = channel();
        self.worker.send(Request::Refresh(reply))?;
        Ok(answer)
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.callback.close();
        let (reply, closed) = channel();
        if self.worker.send(Request::Close(self.id, reply)).is_ok() {
            // The callback is already off. Waiting only lets a short program finish cleaning up.
            let _ = self.worker.wait(&closed);
        }
    }
}

impl AudioBackend for CoreAudioBackend {
    type Stream = Stream;

    /// The devices as they were around the previous call. Also updates the apps for `app_sessions`.
    fn endpoints(&mut self) -> Result<Vec<EndpointInfo>, BackendError> {
        self.update_devices()?;
        Ok(self.devices.0.clone())
    }

    /// Read together with the devices that `endpoints` last returned.
    fn app_sessions(&mut self) -> Result<Vec<AppSessionInfo>, BackendError> {
        Ok(self.devices.1.clone())
    }

    fn open_capture(
        &mut self,
        device_id: &str,
        callback: CaptureCallback,
    ) -> Result<Stream, BackendError> {
        self.open(Target::Input(device_id.into()), Callback::Capture(callback))
    }

    fn open_app_capture(
        &mut self,
        pid: u32,
        callback: CaptureCallback,
    ) -> Result<Stream, BackendError> {
        self.open(Target::App(pid), Callback::Capture(callback))
    }

    fn open_render(
        &mut self,
        device_id: &str,
        callback: RenderCallback,
    ) -> Result<Stream, BackendError> {
        self.open(Target::Output(device_id.into()), Callback::Render(callback))
    }

    /// Only `Silenced` is possible. The tap does the silencing, for as long as the app is captured.
    fn set_app_output(&mut self, _pid: u32, output: &AppOutput) -> Result<(), BackendError> {
        match output {
            AppOutput::Silenced => Ok(()),
            AppOutput::Device(_) => Err(BackendError("macOS cannot move an app".into())),
        }
    }

    /// Closing the capture does it.
    fn restore_app_output(&mut self, _pid: u32) -> Result<(), BackendError> {
        Ok(())
    }
}
