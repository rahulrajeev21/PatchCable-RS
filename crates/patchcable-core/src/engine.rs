//! Opens and closes audio streams so that they match the cables on the switchboard.
//!
//! Each device or app with a cable has one stream. A cable is a [`link`] whose two ends are handed to the two
//! streams' callbacks over lock-free queues, so plugging a cable does not interrupt the others.

use std::collections::BTreeMap;
use std::sync::Arc;

use rtrb::{Consumer, Producer, RingBuffer};

use crate::backend::{AppOutput, AudioBackend, AudioFormat, BackendError};
use crate::graph::{Cable, CableId, MAX_CABLES, NodeId, NodeKind, Switchboard};
use crate::link::{LinkControl, LinkReader, LinkWriter, PeakMeter, link};
use crate::mixer;

/// Something the engine could not do. It tries again when the switchboard next changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Issue {
    /// This device or app could not be opened, so its cables carry no sound.
    StreamFailed { node: NodeId, error: BackendError },
    /// This app's own sound could not be turned off, so it may be heard as well as the cable's copy.
    CannotSilenceApp { node: NodeId, error: BackendError },
}

pub struct Engine<B: AudioBackend> {
    // Dropped in this order: streams must stop before the backend goes.
    captures: BTreeMap<NodeId, OpenStream<B::Stream, LinkWriter>>,
    renders: BTreeMap<NodeId, OpenStream<B::Stream, LinkReader>>,
    routes: BTreeMap<CableId, Route>,
    app_outputs: BTreeMap<u32, AppOutput>,
    issues: Vec<Issue>,
    seen_version: Option<u64>,
    backend: B,
}

struct Route {
    source: NodeId,
    dest: NodeId,
    control: LinkControl,
}

impl<B: AudioBackend> Engine<B> {
    pub fn new(backend: B) -> Self {
        Self {
            captures: BTreeMap::new(),
            renders: BTreeMap::new(),
            routes: BTreeMap::new(),
            app_outputs: BTreeMap::new(),
            issues: Vec::new(),
            seen_version: None,
            backend,
        }
    }

    /// Problems from the last time the cables changed.
    pub fn issues(&self) -> &[Issue] {
        &self.issues
    }

    /// Updates the switchboard's nodes from the system. If the system cannot be read, nothing changes.
    pub fn refresh(&mut self, board: &mut Switchboard) -> Result<(), BackendError> {
        let endpoints = self.backend.endpoints()?;
        let apps = self.backend.app_sessions()?;
        board.update_nodes(&endpoints, &apps);
        Ok(())
    }

    /// Updates the level meters and applies any switchboard changes. Call this every frame.
    pub fn sync(&mut self, board: &mut Switchboard) {
        let meters = self.captures.iter().map(|(id, s)| (id, &s.meter));
        let meters = meters.chain(self.renders.iter().map(|(id, s)| (id, &s.meter)));
        for (id, meter) in meters {
            if let Some(node) = board.node_mut(*id) {
                node.peak_level = (node.peak_level * 0.8).max(meter.take());
            }
        }

        self.captures
            .values_mut()
            .for_each(|s| s.links.free_removed());
        self.renders
            .values_mut()
            .for_each(|s| s.links.free_removed());

        if self.seen_version != Some(board.version()) {
            self.seen_version = Some(board.version());
            let metered: Vec<NodeId> = self
                .captures
                .keys()
                .chain(self.renders.keys())
                .copied()
                .collect();
            self.apply(board);
            for id in metered {
                let closed = !self.captures.contains_key(&id) && !self.renders.contains_key(&id);
                if let Some(node) = board.node_mut(id).filter(|_| closed) {
                    node.peak_level = 0.0;
                }
            }
        }
    }

    fn apply(&mut self, board: &Switchboard) {
        self.issues.clear();
        let direct = self.apply_app_outputs(board);
        let wanted: Vec<&Cable> = board
            .cables()
            .iter()
            .filter(|c| !direct.contains(&c.id))
            .collect();

        // Remove what is no longer wanted. Unused streams go first, so that only running ones get messages.
        let gone: Vec<CableId> = self
            .routes
            .keys()
            .filter(|id| !wanted.iter().any(|c| c.id == **id))
            .copied()
            .collect();
        let gone: Vec<(CableId, Route)> = gone
            .into_iter()
            .filter_map(|id| self.routes.remove(&id).map(|r| (id, r)))
            .collect();
        self.close_unused_streams();
        for (id, route) in gone {
            self.remove_ends(id, &route);
        }

        for cable in wanted {
            if let Some(route) = self.routes.get(&cable.id) {
                route.control.set(cable.gain, cable.muted);
            } else if self.open_render(board, cable.dest) && self.open_capture(board, cable.source)
            {
                self.add_route(cable);
            }
        }
        // An output opens before its source, so it is left unused if the source fails.
        self.close_unused_streams();
    }

    /// Decides where each app's own sound goes, and returns the cables that this alone takes care of.
    fn apply_app_outputs(&mut self, board: &Switchboard) -> Vec<CableId> {
        let mut direct = Vec::new();
        let mut managed = Vec::new();

        for app in board
            .nodes()
            .iter()
            .filter(|n| n.kind == NodeKind::AppOutput)
        {
            let mut cables = board
                .cables()
                .iter()
                .filter(|c| c.source == app.id)
                .peekable();
            if cables.peek().is_none() {
                continue;
            }
            managed.push(app.pid);

            // The system can play the app on one device by itself, but only unchanged. Prefer a virtual one.
            let best = cables
                .filter(|c| !c.muted && (c.gain - 1.0).abs() < 0.01)
                .filter_map(|c| board.node(c.dest).map(|dest| (c, dest)))
                .min_by_key(|(_, dest)| dest.kind != NodeKind::VirtualOutput);
            if let Some((cable, dest)) = best {
                let output = AppOutput::Device(dest.device_id.clone());
                if self.set_app_output(app.pid, output).is_ok() {
                    direct.push(cable.id);
                    continue;
                }
            }
            if let Err(error) = self.set_app_output(app.pid, AppOutput::Silenced) {
                self.issues.push(Issue::CannotSilenceApp {
                    node: app.id,
                    error,
                });
            }
        }

        let released: Vec<u32> = self
            .app_outputs
            .keys()
            .filter(|pid| !managed.contains(pid))
            .copied()
            .collect();
        for pid in released {
            self.restore_app(pid);
        }
        direct
    }

    fn set_app_output(&mut self, pid: u32, output: AppOutput) -> Result<(), BackendError> {
        if self.app_outputs.get(&pid) != Some(&output) {
            self.backend.set_app_output(pid, &output)?;
            self.app_outputs.insert(pid, output);
        }
        Ok(())
    }

    fn restore_app(&mut self, pid: u32) {
        self.app_outputs.remove(&pid);
        // This fails if the app has exited, and then there is nothing left to restore.
        let _ = self.backend.restore_app_output(pid);
    }

    fn open_render(&mut self, board: &Switchboard, id: NodeId) -> bool {
        if self.renders.contains_key(&id) {
            return true;
        }
        let Some(node) = board.node(id) else {
            return false;
        };
        if self.has_failed(id) {
            return false;
        }
        let (links, meter, mut worker) = render_worker();
        let callback = Box::new(move |out: &mut [f32], format| worker.process(out, format));
        let opened = self.backend.open_render(&node.device_id, callback);
        Self::keep_stream(
            &mut self.renders,
            &mut self.issues,
            id,
            opened,
            links,
            meter,
        )
    }

    fn open_capture(&mut self, board: &Switchboard, id: NodeId) -> bool {
        if self.captures.contains_key(&id) {
            return true;
        }
        let Some(node) = board.node(id) else {
            return false;
        };
        if self.has_failed(id) {
            return false;
        }
        let (links, meter, mut worker) = capture_worker();
        let callback = Box::new(move |samples: &[f32], format| worker.process(samples, format));
        let opened = if node.kind == NodeKind::AppOutput {
            self.backend.open_app_capture(node.pid, callback)
        } else {
            self.backend.open_capture(&node.device_id, callback)
        };
        Self::keep_stream(
            &mut self.captures,
            &mut self.issues,
            id,
            opened,
            links,
            meter,
        )
    }

    /// Whether this node already failed during this change. Trying again for each cable could be slow.
    fn has_failed(&self, id: NodeId) -> bool {
        self.issues
            .iter()
            .any(|i| matches!(i, Issue::StreamFailed { node, .. } if *node == id))
    }

    fn keep_stream<T>(
        streams: &mut BTreeMap<NodeId, OpenStream<B::Stream, T>>,
        issues: &mut Vec<Issue>,
        node: NodeId,
        opened: Result<B::Stream, BackendError>,
        links: LinkSender<T>,
        meter: Arc<PeakMeter>,
    ) -> bool {
        match opened {
            Ok(stream) => {
                let open = OpenStream {
                    _stream: stream,
                    links,
                    meter,
                };
                streams.insert(node, open);
                true
            }
            Err(error) => {
                issues.push(Issue::StreamFailed { node, error });
                false
            }
        }
    }

    fn add_route(&mut self, cable: &Cable) {
        let (control, writer, reader) = link(cable.gain, cable.muted);
        let (id, source, dest) = (cable.id, cable.source, cable.dest);
        // Recorded before sending, so that a failed send cleans it up too.
        self.routes.insert(
            id,
            Route {
                source,
                dest,
                control,
            },
        );
        self.send(
            source,
            dest,
            Message::Add(id, writer),
            Message::Add(id, reader),
        );
    }

    fn remove_ends(&mut self, id: CableId, route: &Route) {
        self.send(
            route.source,
            route.dest,
            Message::Remove(id),
            Message::Remove(id),
        );
    }

    /// Sends a message to each end of a route. A stream whose queue is full has stopped running, so it is closed
    /// here and opened again on the next `sync`.
    fn send(
        &mut self,
        source: NodeId,
        dest: NodeId,
        capture: Message<LinkWriter>,
        render: Message<LinkReader>,
    ) {
        let capture_ok = self
            .captures
            .get_mut(&source)
            .is_none_or(|s| s.links.send(capture));
        let render_ok = self
            .renders
            .get_mut(&dest)
            .is_none_or(|s| s.links.send(render));
        if !capture_ok {
            self.captures.remove(&source);
        }
        if !render_ok {
            self.renders.remove(&dest);
        }
        if capture_ok && render_ok {
            return;
        }
        // Drop both ends of every cable that ran through a closed stream.
        self.seen_version = None;
        let (captures, renders) = (&self.captures, &self.renders);
        let orphans: Vec<CableId> = self
            .routes
            .iter()
            .filter(|(_, r)| !captures.contains_key(&r.source) || !renders.contains_key(&r.dest))
            .map(|(id, _)| *id)
            .collect();
        for id in orphans {
            if let Some(route) = self.routes.remove(&id) {
                self.remove_ends(id, &route);
            }
        }
    }

    fn close_unused_streams(&mut self) {
        let routes = &self.routes;
        self.captures
            .retain(|id, _| routes.values().any(|r| r.source == *id));
        self.renders
            .retain(|id, _| routes.values().any(|r| r.dest == *id));
    }
}

impl<B: AudioBackend> Drop for Engine<B> {
    fn drop(&mut self) {
        self.captures.clear();
        self.renders.clear();
        while let Some((&pid, _)) = self.app_outputs.first_key_value() {
            self.restore_app(pid);
        }
    }
}

struct OpenStream<S, T> {
    // Held only to keep the stream running.
    _stream: S,
    links: LinkSender<T>,
    meter: Arc<PeakMeter>,
}

enum Message<T> {
    Add(CableId, T),
    Remove(CableId),
}

/// The engine's side of a stream's list of links.
struct LinkSender<T> {
    messages: Producer<Message<T>>,
    removed: Consumer<T>,
}

/// The audio thread's side. Removed links are sent back, because freeing memory can block.
struct LinkList<T> {
    links: Vec<(CableId, T)>,
    messages: Consumer<Message<T>>,
    removed: Producer<T>,
}

fn link_list<T>() -> (LinkSender<T>, LinkList<T>) {
    // Room for every cable to be replaced at once.
    let (send_message, messages) = RingBuffer::new(MAX_CABLES * 2);
    let (send_removed, removed) = RingBuffer::new(MAX_CABLES);
    let sender = LinkSender {
        messages: send_message,
        removed,
    };
    let list = LinkList {
        links: Vec::with_capacity(MAX_CABLES),
        messages,
        removed: send_removed,
    };
    (sender, list)
}

impl<T> LinkSender<T> {
    fn send(&mut self, message: Message<T>) -> bool {
        self.messages.push(message).is_ok()
    }

    fn free_removed(&mut self) {
        while self.removed.pop().is_ok() {}
    }
}

impl<T> LinkList<T> {
    /// Applies waiting messages. If there is no room to send links back, the rest wait for the next block.
    fn update(&mut self) {
        while !self.removed.is_full() {
            match self.messages.pop() {
                Ok(Message::Add(id, link)) => self.links.push((id, link)),
                Ok(Message::Remove(id)) => {
                    if let Some(at) = self.links.iter().position(|(i, _)| *i == id) {
                        let (_, link) = self.links.swap_remove(at);
                        // Cannot fail: there is room, and only this thread adds to the queue.
                        let _ = self.removed.push(link);
                    }
                }
                Err(_) => break,
            }
        }
    }
}

struct CaptureWorker {
    links: LinkList<LinkWriter>,
    meter: Arc<PeakMeter>,
}

fn capture_worker() -> (LinkSender<LinkWriter>, Arc<PeakMeter>, CaptureWorker) {
    let (sender, links) = link_list();
    let meter = Arc::new(PeakMeter::default());
    (sender, meter.clone(), CaptureWorker { links, meter })
}

impl CaptureWorker {
    fn process(&mut self, samples: &[f32], format: AudioFormat) {
        self.links.update();
        self.meter.record(mixer::peak(samples));
        for (_, link) in &mut self.links.links {
            link.push(samples, format);
        }
    }
}

struct RenderWorker {
    links: LinkList<LinkReader>,
    meter: Arc<PeakMeter>,
}

fn render_worker() -> (LinkSender<LinkReader>, Arc<PeakMeter>, RenderWorker) {
    let (sender, links) = link_list();
    let meter = Arc::new(PeakMeter::default());
    (sender, meter.clone(), RenderWorker { links, meter })
}

impl RenderWorker {
    fn process(&mut self, out: &mut [f32], format: AudioFormat) {
        self.links.update();
        out.fill(0.0);
        for (_, link) in &mut self.links.links {
            link.mix_into(out, format);
        }
        mixer::clamp(out);
        self.meter.record(mixer::peak(out));
    }
}
