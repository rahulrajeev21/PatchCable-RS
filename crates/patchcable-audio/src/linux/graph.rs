//! What PipeWire has told us about its devices, apps and settings. No PipeWire calls are made here.

use std::collections::BTreeMap;

use patchcable_core::backend::*;

use crate::wiring::Port;

pub type Props = BTreeMap<String, String>;

/// Numbers for sandboxed apps whose process id is already taken start here. Linux process ids are never this large.
const FIRST_MADE_UP_PID: u32 = 1 << 22;

#[derive(Default)]
pub struct Graph {
    pub nodes: BTreeMap<u32, Node>,
    /// The properties of each connection to PipeWire. A program can have several.
    pub clients: BTreeMap<u32, Props>,
    ports: BTreeMap<u32, NodePort>,
    /// Settings that are attached to a node, such as the device it should play on.
    settings: BTreeMap<(u32, String), String>,
    apps: Apps,
}

#[derive(Default)]
pub struct Node {
    pub props: Props,
    /// Whether it has played since we first saw it.
    has_played: bool,
    /// The app that this node plays for.
    app: Option<u32>,
}

struct NodePort {
    node: u32,
    is_output: bool,
    is_monitor: bool,
    port: Port,
}

/// Apps that have played something, by the number that the engine knows them by.
#[derive(Default)]
struct Apps {
    known: BTreeMap<u32, App>,
}

struct App {
    key: AppKey,
    name: String,
}

/// The process id, and the sandbox it is from. Each sandbox numbers its processes from 1.
type AppKey = (u32, Option<String>);

/// Where a node was told to play. Older session managers read the id, newer ones the serial number.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Target {
    pub id: Option<String>,
    pub serial: Option<String>,
}

pub const TARGET_ID: &str = "target.node";
pub const TARGET_SERIAL: &str = "target.object";

impl Node {
    fn get(&self, key: &str) -> &str {
        self.props.get(key).map_or("", String::as_str)
    }

    pub fn name(&self) -> &str {
        self.get("node.name")
    }

    fn is_output_device(&self) -> bool {
        let class = self.get("media.class");
        class == "Audio/Duplex" || class.starts_with("Audio/Sink")
    }

    fn is_input_device(&self) -> bool {
        let class = self.get("media.class");
        class == "Audio/Duplex" || class.starts_with("Audio/Source")
    }

    /// Streams in a link group belong to effects and loopbacks, not to an app.
    fn is_app_stream(&self) -> bool {
        self.get("media.class") == "Stream/Output/Audio"
            && !self.props.contains_key("node.link-group")
    }
}

impl Graph {
    pub fn add_props(&mut self, node: u32, props: Props) {
        self.nodes.entry(node).or_default().props.extend(props);
    }

    pub fn played(&mut self, node: u32) {
        if let Some(node) = self.nodes.get_mut(&node) {
            node.has_played = true;
        }
    }

    pub fn add_port(&mut self, id: u32, props: &Props) {
        let number = |key| props.get(key).and_then(|v: &String| v.parse().ok());
        let (Some(node), Some(index)) = (number("node.id"), number("port.id")) else {
            return;
        };
        let port = Port {
            id,
            index,
            channel: props.get("audio.channel").cloned().unwrap_or_default(),
        };
        let is_output = props.get("port.direction").is_some_and(|d| d == "out");
        let is_monitor = props.get("port.monitor").is_some_and(|m| m == "true");
        self.ports.insert(
            id,
            NodePort {
                node,
                is_output,
                is_monitor,
                port,
            },
        );
    }

    pub fn remove(&mut self, id: u32) {
        self.nodes.remove(&id);
        self.ports.remove(&id);
        self.clients.remove(&id);
        self.settings.retain(|(node, _), _| *node != id);
    }

    /// Notes a changed setting. No key means all of the node's settings are gone.
    pub fn set(&mut self, node: u32, key: Option<&str>, value: Option<String>) {
        match (key, value) {
            (None, _) => self.settings.retain(|(n, _), _| *n != node),
            (Some(key), Some(value)) => {
                self.settings.insert((node, key.into()), value);
            }
            (Some(key), None) => {
                self.settings.remove(&(node, key.into()));
            }
        }
    }

    pub fn target(&self, node: u32) -> Target {
        let get = |key: &str| self.settings.get(&(node, key.into())).cloned();
        Target {
            id: get(TARGET_ID),
            serial: get(TARGET_SERIAL),
        }
    }

    /// Lists the apps that have played, for as long as they are connected to PipeWire.
    pub fn update_apps(&mut self) {
        for node in self.nodes.values_mut() {
            if node.app.is_some() || !node.has_played || !node.is_app_stream() {
                continue;
            }
            // Wait until the client is known too, because it says which sandbox the app is in.
            let client = node.props.get("client.id").and_then(|c| c.parse().ok());
            let Some(client) = client.and_then(|c: u32| self.clients.get(&c)) else {
                continue;
            };
            let Some(key) = app_key(&node.props, client) else {
                continue;
            };
            if key.0 == std::process::id() {
                continue;
            }
            let names = [
                node.props.get("application.name"),
                client.get("application.name"),
                node.props.get("application.process.binary"),
                node.props.get("node.name"),
            ];
            let name = names.into_iter().flatten().find(|n| !n.is_empty()).cloned();
            let name = name.unwrap_or_else(|| "App".into());
            node.app = Some(self.apps.number(key, name));
        }

        let none = Props::new();
        let connected: Vec<AppKey> = self
            .clients
            .values()
            .filter_map(|client| app_key(&none, client))
            .collect();
        let nodes = &self.nodes;
        self.apps.known.retain(|number, app| {
            connected.contains(&app.key) || nodes.values().any(|n| n.app == Some(*number))
        });
    }

    /// The streams that an app has open now.
    pub fn streams_of(&self, app: u32) -> Vec<u32> {
        let nodes = self.nodes.iter().filter(|(_, n)| n.app == Some(app));
        nodes.map(|(id, _)| *id).collect()
    }

    pub fn has_app(&self, app: u32) -> bool {
        self.apps.known.contains_key(&app)
    }

    /// Every stream of every app, with the app's number.
    pub fn app_streams(&self) -> Vec<(u32, u32)> {
        let apps = self.nodes.iter().filter_map(|(id, n)| Some((*id, n.app?)));
        apps.collect()
    }

    pub fn input_device(&self, name: &str) -> Option<u32> {
        let found = self
            .nodes
            .iter()
            .find(|(_, n)| n.is_input_device() && n.name() == name);
        found.map(|(id, _)| *id)
    }

    pub fn output_device(&self, name: &str) -> Option<u32> {
        let found = self
            .nodes
            .iter()
            .find(|(_, n)| n.is_output_device() && n.name() == name);
        found.map(|(id, _)| *id)
    }

    pub fn output_ports(&self, node: u32) -> Vec<Port> {
        self.ports_of(node, true)
    }

    pub fn input_ports(&self, node: u32) -> Vec<Port> {
        self.ports_of(node, false)
    }

    fn ports_of(&self, node: u32, is_output: bool) -> Vec<Port> {
        // Monitor ports repeat what a device plays. A virtual microphone has nothing else.
        let class = self.nodes.get(&node).map_or("", |n| n.get("media.class"));
        let use_monitors = class.starts_with("Audio/Source");
        let ports = self.ports.values().filter(|p| p.node == node);
        ports
            .filter(|p| p.is_output == is_output && (use_monitors || !p.is_monitor))
            .map(|p| p.port.clone())
            .collect()
    }

    pub fn endpoints(&self, hidden: &str) -> Vec<EndpointInfo> {
        let default_input = self.default_device("default.audio.source");
        let default_output = self.default_device("default.audio.sink");
        let mut endpoints = Vec::new();
        for (id, node) in self.nodes.iter().filter(|(_, n)| n.name() != hidden) {
            // Only a device from a sound card or Bluetooth belongs to a device object.
            let is_virtual = !node.props.contains_key("device.id");
            let mut add = |ports: Vec<Port>, kind, default: Option<&str>| {
                let rate = node.get("audio.rate").parse().unwrap_or(48_000);
                let name = ["node.description", "node.nick", "node.name"]
                    .into_iter()
                    .map(|key| node.get(key))
                    .find(|name| !name.is_empty());
                endpoints.push(EndpointInfo {
                    id: node.name().into(),
                    name: name.unwrap_or("Audio device").into(),
                    kind,
                    format: AudioFormat::new(rate, ports.len() as u32),
                    is_default: default == Some(node.name()),
                });
            };
            if node.is_input_device() {
                let kind = if is_virtual {
                    EndpointKind::VirtualInput
                } else {
                    EndpointKind::HardwareInput
                };
                add(self.output_ports(*id), kind, default_input);
            }
            if node.is_output_device() {
                let kind = if is_virtual {
                    EndpointKind::VirtualOutput
                } else {
                    EndpointKind::HardwareOutput
                };
                add(self.input_ports(*id), kind, default_output);
            }
        }
        // A device that is still starting up has no channels yet.
        endpoints.retain(|e| e.format.is_valid());
        endpoints
    }

    /// The setting looks like `{"name":"alsa_output.usb"}`, and belongs to no node, which is written as node 0.
    fn default_device(&self, key: &str) -> Option<&str> {
        let value = self.settings.get(&(0, key.into()))?;
        value.split('"').nth(3)
    }

    pub fn app_sessions(&self) -> Vec<AppSessionInfo> {
        let session = |(pid, app): (&u32, &App)| AppSessionInfo {
            pid: *pid,
            name: app.name.clone(),
            endpoint_id: String::new(),
            peak_level: 0.0,
        };
        self.apps.known.iter().map(session).collect()
    }
}

impl Apps {
    fn number(&mut self, key: AppKey, name: String) -> u32 {
        if let Some((number, _)) = self.known.iter().find(|(_, app)| app.key == key) {
            return *number;
        }
        let mut number = key.0;
        if self.known.contains_key(&number) {
            number = FIRST_MADE_UP_PID;
            while self.known.contains_key(&number) {
                number += 1;
            }
        }
        self.known.insert(number, App { key, name });
        number
    }
}

fn app_key(stream: &Props, client: &Props) -> Option<AppKey> {
    // For apps that use PulseAudio, `pipewire.sec.pid` is the process id of PipeWire's PulseAudio server.
    let pid = stream
        .get("application.process.id")
        .or_else(|| client.get("application.process.id"))
        .or_else(|| client.get("pipewire.sec.pid"))?;
    let sandbox = client.get("pipewire.access.portal.app_id");
    Some((pid.parse().ok()?, sandbox.cloned()))
}
