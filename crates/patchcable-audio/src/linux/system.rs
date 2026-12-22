//! Makes PipeWire match what the engine asked for. Runs on the worker thread.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use libspa::utils::dict::DictRef;
use patchcable_core::backend::*;
use pipewire::client::{Client, ClientListener};
use pipewire::context::ContextRc;
use pipewire::core::CoreRc;
use pipewire::link::Link;
use pipewire::loop_::Timeout;
use pipewire::main_loop::MainLoopRc;
use pipewire::metadata::{Metadata, MetadataListener};
use pipewire::node::{Node, NodeChangeMask, NodeListener, NodeState};
use pipewire::properties::{PropertiesBox, properties};
use pipewire::registry::{GlobalObject, RegistryRc};
use pipewire::types::ObjectType;

use super::failed;
use super::graph::{Graph, Props, TARGET_ID, TARGET_SERIAL, Target as Setting};
use super::stream::{SharedCallback, Stream};
use crate::wiring::{Port, capture_links, render_links};

/// How long to wait for PipeWire when connecting and when quitting.
const PATIENCE: Duration = Duration::from_millis(500);

#[derive(Clone)]
pub enum Target {
    Input(String),
    Output(String),
    App(u32),
}

/// Lasts as long as the backend, even if PipeWire restarts.
pub struct System {
    main_loop: MainLoopRc,
    context: ContextRc,
    open: BTreeMap<u64, Open>,
    silenced: BTreeSet<u32>,
    session: Option<Session>,
}

struct Open {
    target: Target,
    callback: SharedCallback,
}

/// One connection to PipeWire. Fields drop in this order, with the connection last.
struct Session {
    streams: BTreeMap<u64, Linked>,
    silence: Option<Node>,
    /// Where silenced streams should go back to.
    original: BTreeMap<u32, Setting>,
    metadata: Option<(u32, Metadata, MetadataListener)>,
    nodes: BTreeMap<u32, (Node, NodeListener)>,
    clients: BTreeMap<u32, (Client, ClientListener)>,
    graph: Graph,
    events: Rc<RefCell<Vec<Event>>>,
    lost: bool,
    done: Option<i32>,
    syncs: i32,
    _registry_listener: pipewire::registry::Listener,
    registry: RegistryRc,
    _core_listener: pipewire::core::Listener,
    core: CoreRc,
}

struct Linked {
    stream: Stream,
    links: BTreeMap<(u32, u32), Link>,
}

/// Collected while PipeWire's loop runs, and handled after it.
enum Event {
    Added(GlobalObject<PropertiesBox>),
    Removed(u32),
    Node {
        id: u32,
        props: Option<Props>,
        is_running: bool,
    },
    Client(u32, Props),
    Setting {
        node: u32,
        key: Option<String>,
        value: Option<String>,
    },
    Done(i32),
    Lost,
}

fn to_props(dict: &DictRef) -> Props {
    dict.iter().map(|(k, v)| (k.into(), v.into())).collect()
}

/// A name that no other copy of PatchCable uses. PipeWire's session manager remembers where apps played, and must not
/// send an app back to a silent output from an earlier run.
fn silence_name() -> String {
    format!("patchcable-silence-{}", std::process::id())
}

impl System {
    pub fn new(main_loop: MainLoopRc) -> Result<Self, BackendError> {
        let context =
            ContextRc::new(&main_loop, None).map_err(failed("Could not start PipeWire"))?;
        Ok(Self {
            main_loop,
            context,
            open: BTreeMap::new(),
            silenced: BTreeSet::new(),
            session: None,
        })
    }

    /// Connects, or connects again after PipeWire restarted.
    fn session(&mut self) -> Result<&mut Session, BackendError> {
        if self.session.is_none() {
            let mut session = Session::connect(&self.context)?;
            // The first answer lists everything, and the second has the details that we then asked for.
            for _ in 0..2 {
                session.wait_for_answer(&self.main_loop)?;
            }
            self.session = Some(session);
            self.update();
        }
        self.session
            .as_mut()
            .ok_or(BackendError("PipeWire stopped".into()))
    }

    /// Handles what PipeWire has said, and changes what needs changing. Call this after every turn of the loop.
    pub fn update(&mut self) {
        let Some(session) = &mut self.session else {
            return;
        };
        session.handle_events();
        if session.lost {
            // The next refresh connects again.
            self.session = None;
            return;
        }
        session.silence_apps(&self.silenced);
        for (id, open) in &self.open {
            session.keep_linked(*id, open);
        }
    }

    pub fn devices(&mut self) -> Result<(Vec<EndpointInfo>, Vec<AppSessionInfo>), BackendError> {
        let graph = &self.session()?.graph;
        Ok((graph.endpoints(&silence_name()), graph.app_sessions()))
    }

    pub fn open(
        &mut self,
        id: u64,
        target: Target,
        callback: SharedCallback,
    ) -> Result<(), BackendError> {
        let session = self.session()?;
        if !session.exists(&target) {
            return Err(BackendError("It is no longer there".into()));
        }
        let open = Open { target, callback };
        session.open(id, &open)?;
        self.open.insert(id, open);
        self.update();
        Ok(())
    }

    pub fn close(&mut self, id: u64) {
        self.open.remove(&id);
        if let Some(session) = &mut self.session {
            session.close(id);
        }
    }

    pub fn silence(&mut self, app: u32) -> Result<(), BackendError> {
        if self.session()?.metadata.is_none() {
            return Err(BackendError(
                "PipeWire has no session manager, such as WirePlumber".into(),
            ));
        }
        self.silenced.insert(app);
        self.update();
        Ok(())
    }

    pub fn restore(&mut self, app: u32) {
        self.silenced.remove(&app);
        self.update();
    }

    /// Puts everything back, and waits until PipeWire has done it.
    pub fn quit(&mut self) {
        self.open.clear();
        self.silenced.clear();
        if let Some(session) = &mut self.session {
            session.streams.clear();
        }
        self.update();
        if let Some(session) = &mut self.session {
            // If PipeWire does not answer, there is nothing more to do.
            let _ = session.wait_for_answer(&self.main_loop);
        }
    }
}

impl Session {
    fn connect(context: &ContextRc) -> Result<Self, BackendError> {
        let core = context
            .connect_rc(None)
            .map_err(failed("Could not reach PipeWire"))?;
        let events = Rc::new(RefCell::new(Vec::new()));
        let sender = |events: &Rc<RefCell<Vec<Event>>>| {
            let events = events.clone();
            move |event| events.borrow_mut().push(event)
        };

        let (done, lost) = (sender(&events), sender(&events));
        let core_listener = core
            .add_listener_local()
            .done(move |id, seq| {
                if id == pipewire::core::PW_ID_CORE {
                    done(Event::Done(seq.seq()));
                }
            })
            .error(move |id, _, code, _| {
                // Other errors are about one object, such as a link to a device that has just gone.
                if id == pipewire::core::PW_ID_CORE && code == -libc::EPIPE {
                    lost(Event::Lost);
                }
            })
            .register();

        let registry = core
            .get_registry_rc()
            .map_err(failed("Could not list PipeWire's devices"))?;
        let (added, removed) = (sender(&events), sender(&events));
        let registry_listener = registry
            .add_listener_local()
            .global(move |global| added(Event::Added(global.to_owned())))
            .global_remove(move |id| removed(Event::Removed(id)))
            .register();

        Ok(Self {
            streams: BTreeMap::new(),
            silence: None,
            original: BTreeMap::new(),
            metadata: None,
            nodes: BTreeMap::new(),
            clients: BTreeMap::new(),
            graph: Graph::default(),
            events,
            lost: false,
            done: None,
            syncs: 0,
            _registry_listener: registry_listener,
            registry,
            _core_listener: core_listener,
            core,
        })
    }

    /// Waits until PipeWire has handled everything we sent.
    fn wait_for_answer(&mut self, main_loop: &MainLoopRc) -> Result<(), BackendError> {
        self.syncs += 1;
        let sync = self.core.sync(self.syncs);
        let sync = sync.map_err(failed("PipeWire does not answer"))?.seq();
        let started = Instant::now();
        while self.done != Some(sync) {
            let left = PATIENCE.saturating_sub(started.elapsed());
            if self.lost || left.is_zero() {
                return Err(BackendError("PipeWire does not answer".into()));
            }
            main_loop.loop_().iterate(Timeout::Finite(left));
            self.handle_events();
        }
        Ok(())
    }

    fn handle_events(&mut self) {
        for event in self.events.take() {
            match event {
                Event::Added(global) => self.added(&global),
                Event::Removed(id) => {
                    self.nodes.remove(&id);
                    self.clients.remove(&id);
                    self.original.remove(&id);
                    if self.metadata.as_ref().is_some_and(|m| m.0 == id) {
                        self.metadata = None;
                    }
                    self.graph.remove(id);
                }
                Event::Node {
                    id,
                    props,
                    is_running,
                } => {
                    // The node may have gone since.
                    if self.nodes.contains_key(&id) {
                        self.graph.add_props(id, props.unwrap_or_default());
                        if is_running {
                            self.graph.played(id);
                        }
                    }
                }
                Event::Client(id, props) => {
                    if self.clients.contains_key(&id) {
                        self.graph.clients.insert(id, props);
                    }
                }
                Event::Setting { node, key, value } => {
                    self.graph.set(node, key.as_deref(), value);
                }
                Event::Done(sync) => self.done = Some(sync),
                Event::Lost => self.lost = true,
            }
        }
        self.graph.update_apps();
    }

    /// Follows a new object. If it has gone already, PipeWire ignores this.
    fn added(&mut self, global: &GlobalObject<PropertiesBox>) {
        let props = global.props.as_ref().map(|p| to_props(p.dict()));
        let props = props.unwrap_or_default();
        let id = global.id;
        let events = self.events.clone();
        match global.type_ {
            ObjectType::Port => self.graph.add_port(id, &props),
            ObjectType::Node => {
                self.graph.add_props(id, props);
                let Ok(node) = self.registry.bind::<Node, _>(global) else {
                    return;
                };
                let listener = node
                    .add_listener_local()
                    .info(move |info| {
                        let changed = info.change_mask().contains(NodeChangeMask::PROPS);
                        let props = info.props().filter(|_| changed).map(to_props);
                        let is_running = matches!(info.state(), NodeState::Running);
                        events.borrow_mut().push(Event::Node {
                            id,
                            props,
                            is_running,
                        });
                    })
                    .register();
                self.nodes.insert(id, (node, listener));
            }
            ObjectType::Client => {
                let Ok(client) = self.registry.bind::<Client, _>(global) else {
                    return;
                };
                let listener = client
                    .add_listener_local()
                    .info(move |info| {
                        if let Some(props) = info.props() {
                            events.borrow_mut().push(Event::Client(id, to_props(props)));
                        }
                    })
                    .register();
                self.clients.insert(id, (client, listener));
            }
            ObjectType::Metadata if props.get("metadata.name").is_some_and(|n| n == "default") => {
                let Ok(metadata) = self.registry.bind::<Metadata, _>(global) else {
                    return;
                };
                let listener = metadata
                    .add_listener_local()
                    .property(move |node, key, _, value| {
                        events.borrow_mut().push(Event::Setting {
                            node,
                            key: key.map(Into::into),
                            value: value.map(Into::into),
                        });
                        0
                    })
                    .register();
                self.metadata = Some((id, metadata, listener));
            }
            _ => {}
        }
    }

    /// Moves silenced apps to an output that nobody hears, and moves the others back. The app keeps playing, so that
    /// it can be captured.
    fn silence_apps(&mut self, silenced: &BTreeSet<u32>) {
        if silenced.is_empty() {
            self.move_streams(silenced, None);
            if let Some(silence) = self.silence.take() {
                let _ = self.core.destroy_object(silence);
            }
            return;
        }
        if self.silence.is_none() {
            let properties = properties! {
                "factory.name" => "support.null-audio-sink",
                "media.class" => "Audio/Sink",
                "node.name" => silence_name(),
                "node.description" => "PatchCable (silent)",
                "audio.position" => "FL,FR",
                "priority.session" => "-1",
            };
            self.silence = self.core.create_object("adapter", &properties).ok();
        }
        self.move_streams(silenced, self.silence_target());
    }

    /// How to refer to the silent output, once PipeWire has made it.
    fn silence_target(&self) -> Option<Setting> {
        let id = self.graph.output_device(&silence_name())?;
        let serial = self.graph.nodes.get(&id)?.props.get("object.serial")?;
        Some(Setting {
            id: Some(id.to_string()),
            serial: Some(serial.clone()),
        })
    }

    fn move_streams(&mut self, silenced: &BTreeSet<u32>, silence: Option<Setting>) {
        let silence = silence.or_else(|| self.silence_target());
        let Some(silence) = silence else {
            return;
        };
        for (stream, app) in self.graph.app_streams() {
            let now = self.graph.target(stream);
            let is_silent = now.id == silence.id || now.serial == silence.serial;
            if silenced.contains(&app) {
                if !is_silent {
                    self.original.insert(stream, now);
                }
                self.set_target(stream, &silence);
            } else if is_silent {
                // The session manager may also have sent it here, because the app was here before.
                let original = self.original.remove(&stream).unwrap_or_default();
                self.set_target(stream, &original);
            }
        }
    }

    fn set_target(&mut self, stream: u32, to: &Setting) {
        let now = self.graph.target(stream);
        let Some((_, metadata, _)) = &self.metadata else {
            return;
        };
        for (key, now, to) in [
            (TARGET_ID, &now.id, &to.id),
            (TARGET_SERIAL, &now.serial, &to.serial),
        ] {
            if now != to {
                let kind = to.as_ref().map(|_| "Spa:Id");
                metadata.set_property(stream, key, kind, to.as_deref());
                // PipeWire repeats this to us later. Until then, do not send it again.
                self.graph.set(stream, Some(key), to.clone());
            }
        }
    }

    fn exists(&self, target: &Target) -> bool {
        match target {
            Target::Input(name) => self.graph.input_device(name).is_some(),
            Target::Output(name) => self.graph.output_device(name).is_some(),
            Target::App(app) => self.graph.has_app(*app),
        }
    }

    fn open(&mut self, id: u64, open: &Open) -> Result<(), BackendError> {
        let (is_capture, channels) = match &open.target {
            Target::Output(name) => {
                let device = self.graph.output_device(name);
                let ports = device.map(|d| self.graph.input_ports(d).len());
                (false, if ports == Some(1) { 1 } else { 2 })
            }
            Target::Input(_) | Target::App(_) => (true, 2),
        };
        let stream = Stream::open(&self.core, open.callback.clone(), is_capture, channels)?;
        let links = BTreeMap::new();
        self.streams.insert(id, Linked { stream, links });
        Ok(())
    }

    fn close(&mut self, id: u64) {
        if let Some(linked) = self.streams.remove(&id) {
            for link in linked.links.into_values() {
                let _ = self.core.destroy_object(link);
            }
        }
    }

    /// Links a stream to its device or app. Apps open and close streams at any time, and devices come and go.
    fn keep_linked(&mut self, id: u64, open: &Open) {
        if !self.streams.contains_key(&id) {
            // PipeWire has restarted. If this fails, the next update tries again.
            let _ = self.open(id, open);
        }
        let Some(linked) = self.streams.get_mut(&id) else {
            return;
        };
        let Some(node) = linked.stream.node() else {
            return;
        };
        let graph = &self.graph;
        let from = |sources: Vec<u32>| -> Vec<(u32, u32)> {
            let ours = graph.input_ports(node);
            let ports = |source: &u32| -> Vec<Port> { graph.output_ports(*source) };
            sources
                .iter()
                .flat_map(|s| capture_links(&ports(s), &ours))
                .collect()
        };
        let wanted = match &open.target {
            Target::Input(name) => from(graph.input_device(name).into_iter().collect()),
            Target::App(app) => from(graph.streams_of(*app)),
            Target::Output(name) => graph.output_device(name).map_or(Vec::new(), |device| {
                render_links(&graph.output_ports(node), &graph.input_ports(device))
            }),
        };

        let core = &self.core;
        let old: Vec<(u32, u32)> = linked.links.keys().copied().collect();
        for pair in old.iter().filter(|pair| !wanted.contains(pair)) {
            if let Some(link) = linked.links.remove(pair) {
                let _ = core.destroy_object(link);
            }
        }
        for pair in wanted {
            if linked.links.contains_key(&pair) {
                continue;
            }
            let properties = properties! {
                "link.output.port" => pair.0.to_string(),
                "link.input.port" => pair.1.to_string(),
            };
            if let Ok(link) = core.create_object("link-factory", &properties) {
                linked.links.insert(pair, link);
            }
        }
    }
}
