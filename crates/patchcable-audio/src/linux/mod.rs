//! PipeWire, for Linux.
//!
//! PipeWire's objects must stay on one thread, so a worker thread owns them. The main thread sends it requests.

mod graph;
mod stream;
mod system;

use std::cell::RefCell;
use std::fmt::Display;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread;
use std::time::Duration;

use patchcable_core::backend::*;
use pipewire::channel;
use pipewire::loop_::Timeout;
use pipewire::main_loop::MainLoopRc;

use self::stream::{Callback, SharedCallback};
use self::system::{System, Target};
use crate::gate::Gate;

/// How long the main thread waits for an answer. The worker takes this long only if PipeWire is stuck.
const PATIENCE: Duration = Duration::from_secs(2);

type Devices = (Vec<EndpointInfo>, Vec<AppSessionInfo>);
type Reply<T> = SyncSender<Result<T, BackendError>>;

enum Request {
    Refresh(Reply<Devices>),
    Open {
        id: u64,
        target: Target,
        callback: SharedCallback,
        reply: Reply<()>,
    },
    Close(u64),
    Silence(u32, Reply<()>),
    Restore(u32, Reply<()>),
    Quit(Reply<()>),
}

/// PipeWire. An app is captured by linking to its streams, and silenced by moving it to an output that nobody hears.
pub struct PipeWireBackend {
    requests: channel::Sender<Request>,
    apps: Vec<AppSessionInfo>,
    next_id: u64,
}

/// An open stream. Dropping it stops the callback at once.
pub struct Stream {
    id: u64,
    callback: SharedCallback,
    requests: channel::Sender<Request>,
}

fn failed<E: Display>(what: &'static str) -> impl Fn(E) -> BackendError {
    move |error| BackendError(format!("{what}: {error}"))
}

/// Runs until a `Quit` request.
fn work(requests: channel::Receiver<Request>) -> Result<(), BackendError> {
    pipewire::init();
    let main_loop = MainLoopRc::new(None).map_err(failed("Could not start PipeWire"))?;
    let mut system = System::new(main_loop.clone())?;

    // Handled outside the loop, because handling a request can run the loop.
    let waiting = Rc::new(RefCell::new(Vec::new()));
    let queue = waiting.clone();
    let _attached = requests.attach(main_loop.loop_(), move |r| queue.borrow_mut().push(r));

    // The main thread may have stopped waiting, so a failed reply is fine.
    loop {
        main_loop.loop_().iterate(Timeout::Infinite);
        system.update();
        for request in waiting.take() {
            match request {
                Request::Refresh(reply) => {
                    let _ = reply.send(system.devices());
                }
                Request::Open {
                    id,
                    target,
                    callback,
                    reply,
                } => {
                    let _ = reply.send(system.open(id, target, callback));
                }
                Request::Close(id) => system.close(id),
                Request::Silence(app, reply) => {
                    let _ = reply.send(system.silence(app));
                }
                Request::Restore(app, reply) => {
                    system.restore(app);
                    let _ = reply.send(Ok(()));
                }
                Request::Quit(reply) => {
                    system.quit();
                    let _ = reply.send(Ok(()));
                    return Ok(());
                }
            }
        }
    }
}

impl Default for PipeWireBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl PipeWireBackend {
    pub fn new() -> Self {
        let (requests, received) = channel::channel();
        thread::spawn(move || work(received));
        Self {
            requests,
            apps: Vec::new(),
            next_id: 0,
        }
    }

    fn ask<T>(&self, request: impl FnOnce(Reply<T>) -> Request) -> Result<T, BackendError> {
        let (reply, answer): (_, Receiver<_>) = sync_channel(1);
        self.requests
            .send(request(reply))
            .map_err(|_| BackendError("The audio thread has stopped".into()))?;
        answer
            .recv_timeout(PATIENCE)
            .map_err(failed("PipeWire does not answer"))?
    }

    fn open(&mut self, target: Target, callback: Callback) -> Result<Stream, BackendError> {
        self.next_id += 1;
        // Created first, so that an early return closes it.
        let stream = Stream {
            id: self.next_id,
            callback: Arc::new(Gate::new(callback)),
            requests: self.requests.clone(),
        };
        self.ask(|reply| Request::Open {
            id: stream.id,
            target,
            callback: stream.callback.clone(),
            reply,
        })?;
        Ok(stream)
    }
}

impl Drop for PipeWireBackend {
    fn drop(&mut self) {
        // Apps must get their sound back before the program ends.
        let _ = self.ask(Request::Quit);
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.callback.close();
        let _ = self.requests.send(Request::Close(self.id));
    }
}

impl AudioBackend for PipeWireBackend {
    type Stream = Stream;

    /// Also reads the apps, for the next call to `app_sessions`.
    fn endpoints(&mut self) -> Result<Vec<EndpointInfo>, BackendError> {
        let (endpoints, apps) = self.ask(Request::Refresh)?;
        self.apps = apps;
        Ok(endpoints)
    }

    /// The apps as they were at the last call to `endpoints`.
    fn app_sessions(&mut self) -> Result<Vec<AppSessionInfo>, BackendError> {
        Ok(self.apps.clone())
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

    /// PipeWire could move the app to the device itself. We play a copy instead, so that the level meters work and the
    /// gain can change without a gap.
    fn set_app_output(&mut self, pid: u32, output: &AppOutput) -> Result<(), BackendError> {
        match output {
            AppOutput::Silenced => self.ask(|reply| Request::Silence(pid, reply)),
            AppOutput::Device(_) => Err(BackendError("The engine plays apps itself".into())),
        }
    }

    fn restore_app_output(&mut self, pid: u32) -> Result<(), BackendError> {
        self.ask(|reply| Request::Restore(pid, reply))
    }
}
