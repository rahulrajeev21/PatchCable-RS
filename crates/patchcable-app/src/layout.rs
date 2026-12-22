//! Where cards and cables go on the patchbay. Shared by drawing and mouse handling.

use iced::{Point, Rectangle, Size, Vector};

use patchcable_core::graph::{Cable, CableId, NodeId, NodeKind, NodeSide, Switchboard};

const MARGIN: f32 = 20.0;
const CARD_HEIGHT: f32 = 58.0;
const CARD_GAP: f32 = 8.0;
/// How close the mouse must be to a cable to touch it.
const CABLE_REACH: f32 = 12.0;

const SOURCE_ORDER: &[NodeKind] = &[
    NodeKind::AppOutput,
    NodeKind::HardwareInput,
    NodeKind::VirtualInput,
];
const DEST_ORDER: &[NodeKind] = &[NodeKind::HardwareOutput, NodeKind::VirtualOutput];

/// How far each rack is scrolled down.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Scroll {
    pub sources: f32,
    pub dests: f32,
}

pub struct Card {
    pub node: NodeId,
    pub side: NodeSide,
    pub bounds: Rectangle,
    pub jack: Point,
}

pub struct Layout {
    pub cards: Vec<Card>,
    /// The scroll position, limited to the content.
    pub scroll: Scroll,
}

impl Layout {
    pub fn new(board: &Switchboard, size: Size, scroll: Scroll) -> Self {
        let width = (size.width * 0.34).clamp(240.0, 410.0);
        let mut cards = Vec::new();
        let mut rack = |side, kinds: &[NodeKind], x: f32, jack_x: f32, scroll: f32| {
            let nodes: Vec<_> = kinds
                .iter()
                .flat_map(|kind| board.nodes().iter().filter(move |n| n.kind == *kind))
                .collect();
            let content = nodes.len() as f32 * (CARD_HEIGHT + CARD_GAP) + CARD_GAP;
            let scroll = scroll.clamp(0.0, (content - size.height).max(0.0));
            for (i, node) in nodes.into_iter().enumerate() {
                let y = CARD_GAP + i as f32 * (CARD_HEIGHT + CARD_GAP) - scroll;
                cards.push(Card {
                    node: node.id,
                    side,
                    bounds: Rectangle::new(Point::new(x, y), Size::new(width, CARD_HEIGHT)),
                    jack: Point::new(jack_x, y + CARD_HEIGHT / 2.0),
                });
            }
            scroll
        };

        let right = size.width - MARGIN - width;
        let sources = rack(
            NodeSide::Source,
            SOURCE_ORDER,
            MARGIN,
            MARGIN + width - 18.0,
            scroll.sources,
        );
        let dests = rack(
            NodeSide::Destination,
            DEST_ORDER,
            right,
            right + 18.0,
            scroll.dests,
        );
        Self {
            cards,
            scroll: Scroll { sources, dests },
        }
    }

    pub fn card(&self, node: NodeId) -> Option<&Card> {
        self.cards.iter().find(|c| c.node == node)
    }

    pub fn card_at(&self, point: Point) -> Option<&Card> {
        self.cards.iter().find(|c| c.bounds.contains(point))
    }

    pub fn curve(&self, cable: &Cable) -> Option<Curve> {
        let source = self.card(cable.source)?.jack;
        let dest = self.card(cable.dest)?.jack;
        Some(Curve::between(source, dest))
    }

    /// The nearest cable within reach. Cards are on top of cables.
    pub fn cable_at(&self, board: &Switchboard, point: Point) -> Option<CableId> {
        if self.card_at(point).is_some() {
            return None;
        }
        let distances = board
            .cables()
            .iter()
            .filter_map(|c| Some((c.id, self.curve(c)?.distance(point))));
        distances
            .filter(|(_, distance)| *distance < CABLE_REACH)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(id, _)| id)
    }
}

/// A hanging cable, as a cubic Bézier curve.
#[derive(Clone, Copy, Debug)]
pub struct Curve {
    pub from: Point,
    pub control_a: Point,
    pub control_b: Point,
    pub to: Point,
}

impl Curve {
    pub fn between(from: Point, to: Point) -> Self {
        let dx = (to.x - from.x).abs();
        let reach = (dx * 0.45).max(60.0);
        let sag = (18.0 + dx * 0.12).min(70.0);
        Self {
            from,
            control_a: from + Vector::new(reach, sag),
            control_b: to + Vector::new(-reach, sag),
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
        const STEPS: u8 = 20;
        let mut nearest = f32::INFINITY;
        let mut a = self.from;
        for i in 1..=STEPS {
            let b = self.at(f32::from(i) / f32::from(STEPS));
            let (ab, ap) = (b - a, point - a);
            let length_squared = (ab.x * ab.x + ab.y * ab.y).max(0.0001);
            let t = ((ap.x * ab.x + ap.y * ab.y) / length_squared).clamp(0.0, 1.0);
            nearest = nearest.min(point.distance(a + ab * t));
            a = b;
        }
        nearest
    }
}
