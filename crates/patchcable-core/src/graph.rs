//! Nodes (devices and apps) and the cables between them.

use crate::backend::{AppSessionInfo, AudioFormat, EndpointInfo, EndpointKind};

pub const MAX_CABLES: usize = 256;
pub const MAX_GAIN: f32 = 2.0;
pub const CABLE_COLORS: u8 = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CableId(u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    HardwareInput,
    AppOutput,
    VirtualInput,
    HardwareOutput,
    VirtualOutput,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeSide {
    Source,
    Destination,
}

impl NodeKind {
    pub fn side(self) -> NodeSide {
        match self {
            Self::HardwareInput | Self::AppOutput | Self::VirtualInput => NodeSide::Source,
            Self::HardwareOutput | Self::VirtualOutput => NodeSide::Destination,
        }
    }
}

impl From<EndpointKind> for NodeKind {
    fn from(kind: EndpointKind) -> Self {
        match kind {
            EndpointKind::HardwareInput => Self::HardwareInput,
            EndpointKind::HardwareOutput => Self::HardwareOutput,
            EndpointKind::VirtualInput => Self::VirtualInput,
            EndpointKind::VirtualOutput => Self::VirtualOutput,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Node {
    pub id: NodeId,
    pub kind: NodeKind,
    /// The device's id. For an app, the device it was last seen playing on.
    pub device_id: String,
    pub name: String,
    /// The process id of an app; 0 for a device.
    pub pid: u32,
    pub format: AudioFormat,
    pub peak_level: f32,
    pub is_default: bool,
}

impl Node {
    pub fn side(&self) -> NodeSide {
        self.kind.side()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cable {
    pub id: CableId,
    pub source: NodeId,
    pub dest: NodeId,
    pub gain: f32,
    pub muted: bool,
    pub color_index: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectError {
    UnknownNode,
    UnknownCable,
    /// A cable must run from a source to a destination.
    WrongDirection,
    AlreadyConnected(CableId),
    TooManyCables,
}

#[derive(Default)]
pub struct Switchboard {
    nodes: Vec<Node>,
    cables: Vec<Cable>,
    last_node_id: u32,
    last_cable_id: u32,
    next_color: u8,
    version: u64,
}

impl Switchboard {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    pub fn cables(&self) -> &[Cable] {
        &self.cables
    }

    /// Goes up whenever a node is added or removed, or a cable changes.
    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    pub(crate) fn node_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        self.nodes.iter_mut().find(|n| n.id == id)
    }

    pub fn node_by_name(&self, name: &str, side: NodeSide) -> Option<&Node> {
        self.nodes
            .iter()
            .find(|n| n.side() == side && n.name == name)
    }

    pub fn cable(&self, id: CableId) -> Option<&Cable> {
        self.cables.iter().find(|c| c.id == id)
    }

    /// Updates the nodes to match what the system reports. Nodes that are gone lose their cables.
    pub fn update_nodes(&mut self, endpoints: &[EndpointInfo], apps: &[AppSessionInfo]) {
        let mut seen: Vec<NodeId> = endpoints.iter().map(|e| self.upsert_endpoint(e)).collect();
        seen.extend(apps.iter().map(|a| self.upsert_app(a)));

        let before = self.nodes.len();
        self.nodes.retain(|n| seen.contains(&n.id));
        if self.nodes.len() != before {
            self.cables
                .retain(|c| seen.contains(&c.source) && seen.contains(&c.dest));
            self.version += 1;
        }
    }

    pub fn upsert_endpoint(&mut self, info: &EndpointInfo) -> NodeId {
        let kind = NodeKind::from(info.kind);
        if let Some(node) = self
            .nodes
            .iter_mut()
            .find(|n| n.kind == kind && n.device_id == info.id)
        {
            node.name.clone_from(&info.name);
            node.format = info.format;
            node.is_default = info.is_default;
            return node.id;
        }
        self.add_node(|id| Node {
            id,
            kind,
            device_id: info.id.clone(),
            name: info.name.clone(),
            pid: 0,
            format: info.format,
            peak_level: 0.0,
            is_default: info.is_default,
        })
    }

    pub fn upsert_app(&mut self, info: &AppSessionInfo) -> NodeId {
        if let Some(node) = self
            .nodes
            .iter_mut()
            .find(|n| n.kind == NodeKind::AppOutput && n.pid == info.pid)
        {
            node.name.clone_from(&info.name);
            node.device_id.clone_from(&info.endpoint_id);
            node.peak_level = (node.peak_level * 0.7).max(info.peak_level);
            return node.id;
        }
        self.add_node(|id| Node {
            id,
            kind: NodeKind::AppOutput,
            device_id: info.endpoint_id.clone(),
            name: info.name.clone(),
            pid: info.pid,
            format: AudioFormat::new(48_000, 2),
            peak_level: info.peak_level,
            is_default: false,
        })
    }

    fn add_node(&mut self, make: impl FnOnce(NodeId) -> Node) -> NodeId {
        self.last_node_id += 1;
        let id = NodeId(self.last_node_id);
        self.nodes.push(make(id));
        self.version += 1;
        id
    }

    pub fn connect(&mut self, source: NodeId, dest: NodeId) -> Result<CableId, ConnectError> {
        self.check_ends(source, dest)?;
        if self.cables.len() >= MAX_CABLES {
            return Err(ConnectError::TooManyCables);
        }

        let id = self.new_cable_id();
        self.cables.push(Cable {
            id,
            source,
            dest,
            gain: 1.0,
            muted: false,
            color_index: self.next_color,
        });
        self.next_color = (self.next_color + 1) % CABLE_COLORS;
        self.version += 1;
        Ok(id)
    }

    /// Moves one end of a cable to another node: the source end to a source, or the destination end to a destination.
    /// The cable keeps its gain, mute and color. It gets a new id, so that the engine routes it again.
    pub fn move_cable(&mut self, id: CableId, to: NodeId) -> Result<CableId, ConnectError> {
        let index = self.cables.iter().position(|c| c.id == id);
        let index = index.ok_or(ConnectError::UnknownCable)?;
        let side = self.node(to).ok_or(ConnectError::UnknownNode)?.side();
        let cable = &self.cables[index];
        let (source, dest) = match side {
            NodeSide::Source => (to, cable.dest),
            NodeSide::Destination => (cable.source, to),
        };
        if (source, dest) == (cable.source, cable.dest) {
            return Ok(id);
        }
        self.check_ends(source, dest)?;

        let new_id = self.new_cable_id();
        let cable = &mut self.cables[index];
        (cable.id, cable.source, cable.dest) = (new_id, source, dest);
        self.version += 1;
        Ok(new_id)
    }

    /// Whether a new cable may run between these nodes.
    fn check_ends(&self, source: NodeId, dest: NodeId) -> Result<(), ConnectError> {
        let (Some(src), Some(dst)) = (self.node(source), self.node(dest)) else {
            return Err(ConnectError::UnknownNode);
        };
        if src.side() != NodeSide::Source || dst.side() != NodeSide::Destination {
            return Err(ConnectError::WrongDirection);
        }
        let mut cables = self.cables.iter();
        match cables.find(|c| c.source == source && c.dest == dest) {
            Some(existing) => Err(ConnectError::AlreadyConnected(existing.id)),
            None => Ok(()),
        }
    }

    fn new_cable_id(&mut self) -> CableId {
        self.last_cable_id += 1;
        CableId(self.last_cable_id)
    }

    /// Returns whether the cable existed.
    pub fn disconnect(&mut self, id: CableId) -> bool {
        self.remove_cables(|c| c.id == id) > 0
    }

    /// Unplugs every cable on a node and returns how many there were.
    pub fn disconnect_node(&mut self, id: NodeId) -> usize {
        self.remove_cables(|c| c.source == id || c.dest == id)
    }

    /// Unplugs every cable and returns how many there were.
    pub fn clear_cables(&mut self) -> usize {
        self.remove_cables(|_| true)
    }

    fn remove_cables(&mut self, remove: impl Fn(&Cable) -> bool) -> usize {
        let before = self.cables.len();
        self.cables.retain(|c| !remove(c));
        let removed = before - self.cables.len();
        if removed > 0 {
            self.version += 1;
        }
        removed
    }

    /// Sets the gain, limited to 0 to `MAX_GAIN`. Returns false for an unknown cable or a gain that is not a number.
    pub fn set_gain(&mut self, id: CableId, gain: f32) -> bool {
        if gain.is_nan() {
            return false;
        }
        self.edit_cable(id, |c| c.gain = gain.clamp(0.0, MAX_GAIN))
    }

    /// Returns false for an unknown cable.
    pub fn toggle_mute(&mut self, id: CableId) -> bool {
        self.edit_cable(id, |c| c.muted = !c.muted)
    }

    fn edit_cable(&mut self, id: CableId, edit: impl FnOnce(&mut Cable)) -> bool {
        let Some(cable) = self.cables.iter_mut().find(|c| c.id == id) else {
            return false;
        };
        edit(cable);
        self.version += 1;
        true
    }
}
