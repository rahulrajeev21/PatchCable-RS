//! Where cards, plugs and cables go in the Slint window. Shared by drawing and mouse handling.

use patchcable_core::graph::{Cable, CableId, NodeId, NodeKind, NodeSide, Switchboard};

const MARGIN: f32 = 24.0;
const CARD_HEIGHT: f32 = 84.0;
const CARD_GAP: f32 = 12.0;
/// From the inner edge of a card to the middle of its jack.
const JACK_INSET: f32 = 38.0;
/// How close the mouse must be to the middle of a plug to grab it.
const PLUG_REACH: f32 = 20.0;
/// How close the mouse must be to a cable to touch it.
const CABLE_REACH: f32 = 12.0;
/// How far apart plugs in the same jack are, and the most that all of them may take up.
const PLUG_SPREAD: f32 = 24.0;
const MOST_SPREAD: f32 = 56.0;

const SOURCE_ORDER: &[NodeKind] = &[
    NodeKind::AppOutput,
    NodeKind::HardwareInput,
    NodeKind::VirtualInput,
];
const DEST_ORDER: &[NodeKind] = &[NodeKind::HardwareOutput, NodeKind::VirtualOutput];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub fn distance(self, other: Self) -> f32 {
        (self.x - other.x).hypot(self.y - other.y)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

/// One list's scroll position, limited to its content.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Scroll {
    pub offset: f32,
    pub content: f32,
}

impl Scroll {
    pub fn new(offset: f32, content: f32, space: f32) -> Self {
        Self {
            offset: offset.clamp(0.0, (content - space).max(0.0)),
            content,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Card {
    pub node: NodeId,
    pub side: NodeSide,
    pub corner: Point,
    pub size: Size,
    pub jack: Point,
}

impl Card {
    fn contains(&self, point: Point) -> bool {
        let (x, y) = (point.x - self.corner.x, point.y - self.corner.y);
        (0.0..self.size.width).contains(&x) && (0.0..self.size.height).contains(&y)
    }
}

/// One end of a cable.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plug {
    pub cable: CableId,
    pub side: NodeSide,
}

pub struct Rack {
    pub cards: Vec<Card>,
    /// In the order of the switchboard's cables.
    pub cables: Vec<(CableId, Curve)>,
    pub sources: Scroll,
    pub dests: Scroll,
}

impl Rack {
    /// `sources` and `dests` are how far each list is scrolled down.
    pub fn new(board: &Switchboard, size: Size, sources: f32, dests: f32) -> Self {
        let width = (size.width * 0.34).clamp(300.0, 410.0);
        let mut cards = Vec::new();
        let mut list = |side, kinds: &[NodeKind], x: f32, jack_x: f32, offset: f32| {
            let nodes: Vec<_> = kinds
                .iter()
                .flat_map(|kind| board.nodes().iter().filter(move |n| n.kind == *kind))
                .collect();
            let content = nodes.len() as f32 * (CARD_HEIGHT + CARD_GAP) + CARD_GAP;
            let scroll = Scroll::new(offset, content, size.height);
            for (i, node) in nodes.into_iter().enumerate() {
                let y = CARD_GAP + i as f32 * (CARD_HEIGHT + CARD_GAP) - scroll.offset;
                cards.push(Card {
                    node: node.id,
                    side,
                    corner: Point::new(x, y),
                    size: Size {
                        width,
                        height: CARD_HEIGHT,
                    },
                    jack: Point::new(jack_x, y + CARD_HEIGHT / 2.0),
                });
            }
            scroll
        };
        let sources = list(
            NodeSide::Source,
            SOURCE_ORDER,
            MARGIN,
            MARGIN + width - JACK_INSET,
            sources,
        );
        let right = size.width - MARGIN - width;
        let dests = list(
            NodeSide::Destination,
            DEST_ORDER,
            right,
            right + JACK_INSET,
            dests,
        );

        let mut rack = Self {
            cards,
            cables: Vec::new(),
            sources,
            dests,
        };
        rack.cables = board
            .cables()
            .iter()
            .filter_map(|cable| {
                let from = rack.plug_position(board, cable, NodeSide::Source)?;
                let to = rack.plug_position(board, cable, NodeSide::Destination)?;
                Some((cable.id, Curve::between(from, to)))
            })
            .collect();
        rack
    }

    /// Plugs in the same jack sit above each other, so that each can be seen and grabbed.
    fn plug_position(&self, board: &Switchboard, cable: &Cable, side: NodeSide) -> Option<Point> {
        let node = end(cable, side);
        let jack = self.card(node)?.jack;
        let sharing = || board.cables().iter().filter(|c| end(c, side) == node);
        let index = sharing().position(|c| c.id == cable.id)? as f32;
        let gaps = sharing().count() as f32 - 1.0;
        let gap = PLUG_SPREAD.min(MOST_SPREAD / gaps.max(1.0));
        Some(Point::new(jack.x, jack.y + (index - gaps / 2.0) * gap))
    }

    pub fn card(&self, node: NodeId) -> Option<&Card> {
        self.cards.iter().find(|c| c.node == node)
    }

    pub fn card_at(&self, point: Point) -> Option<&Card> {
        self.cards.iter().find(|c| c.contains(point))
    }

    /// The nearest plug that the mouse can grab.
    pub fn plug_at(&self, point: Point) -> Option<Plug> {
        let plugs = self.cables.iter().flat_map(|(cable, curve)| {
            [
                (NodeSide::Source, curve.from),
                (NodeSide::Destination, curve.to),
            ]
            .map(|(side, at)| {
                let plug = Plug {
                    cable: *cable,
                    side,
                };
                (plug, at.distance(point))
            })
        });
        nearest(plugs, PLUG_REACH)
    }

    /// The nearest cable within reach. Cards are on top of cables.
    pub fn cable_at(&self, point: Point) -> Option<CableId> {
        if self.card_at(point).is_some() {
            return None;
        }
        let distances = self.cables.iter().map(|(id, c)| (*id, c.distance(point)));
        nearest(distances, CABLE_REACH)
    }
}

/// The node at one end of a cable.
pub fn end(cable: &Cable, side: NodeSide) -> NodeId {
    match side {
        NodeSide::Source => cable.source,
        NodeSide::Destination => cable.dest,
    }
}

fn nearest<T>(things: impl Iterator<Item = (T, f32)>, reach: f32) -> Option<T> {
    things
        .filter(|(_, distance)| *distance < reach)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(thing, _)| thing)
}

/// A hanging cable, as a cubic Bézier curve from a source to a destination.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curve {
    pub from: Point,
    pub control_a: Point,
    pub control_b: Point,
    pub to: Point,
}

impl Curve {
    pub fn between(from: Point, to: Point) -> Self {
        let dx = (to.x - from.x).abs();
        let reach = (dx * 0.35).max(50.0);
        let sag = 60.0 + dx * 0.18;
        Self {
            from,
            control_a: Point::new(from.x + reach, from.y + sag),
            control_b: Point::new(to.x - reach, to.y + sag),
            to,
        }
    }

    pub fn at(&self, t: f32) -> Point {
        let u = 1.0 - t;
        let weights = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
        let points = [self.from, self.control_a, self.control_b, self.to];
        let sum =
            |axis: fn(&Point) -> f32| weights.iter().zip(&points).map(|(w, p)| w * axis(p)).sum();
        Point::new(sum(|p| p.x), sum(|p| p.y))
    }

    pub fn distance(&self, point: Point) -> f32 {
        const STEPS: u8 = 24;
        let mut nearest = f32::INFINITY;
        let mut a = self.from;
        for i in 1..=STEPS {
            let b = self.at(f32::from(i) / f32::from(STEPS));
            let (ab, ap) = (
                Point::new(b.x - a.x, b.y - a.y),
                Point::new(point.x - a.x, point.y - a.y),
            );
            let length_squared = (ab.x * ab.x + ab.y * ab.y).max(0.0001);
            let t = ((ap.x * ab.x + ap.y * ab.y) / length_squared).clamp(0.0, 1.0);
            let closest = Point::new(a.x + ab.x * t, a.y + ab.y * t);
            nearest = nearest.min(point.distance(closest));
            a = b;
        }
        nearest
    }
}
