//! The canvas: device and app cards, with cables between them.

use iced::alignment::{Horizontal, Vertical};
use iced::mouse::{self, Button, ScrollDelta};
use iced::widget::canvas::{self, Action, Event, Frame, Geometry, Path, Stroke, Text, stroke};
use iced::{Color, Pixels, Point, Rectangle, Renderer, Size, Theme, Vector, color};

use patchcable_core::graph::{Cable, Node, NodeId, NodeKind, NodeSide, Switchboard};

use crate::app::Message;
use crate::layout::{Card, Curve, Layout, Scroll};
use crate::session::percent;

const CABLE_COLORS: [Color; 6] = [
    color!(0x22d3ee),
    color!(0xf59e0b),
    color!(0x34d399),
    color!(0xf472b6),
    color!(0xa78bfa),
    color!(0xfb7185),
];
const HIGHLIGHT: Color = color!(0x38bdf8);
const MUTED: Color = color!(0x6e7380);
const RED: Color = color!(0xf43f5e);

pub struct Patchbay<'a> {
    pub board: &'a Switchboard,
}

#[derive(Default)]
pub struct State {
    dragging_from: Option<NodeId>,
    scroll: Scroll,
}

impl canvas::Program<Message> for Patchbay<'_> {
    type State = State;

    fn update(
        &self,
        state: &mut State,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<Message>> {
        let Event::Mouse(event) = event else {
            return None;
        };
        // A drag ends wherever the button is released, even outside the canvas.
        if *event == mouse::Event::ButtonReleased(Button::Left) {
            let from = state.dragging_from.take()?;
            let message = cursor
                .position_in(bounds)
                .and_then(|point| self.drop_cable(state, bounds.size(), from, point));
            return Some(message.map_or_else(Action::request_redraw, Action::publish));
        }
        if matches!(
            event,
            mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft
        ) {
            return Some(Action::request_redraw());
        }

        let point = cursor.position_in(bounds)?;
        let layout = Layout::new(self.board, bounds.size(), state.scroll);
        let card = layout.card_at(point);
        let cable = layout.cable_at(self.board, point);
        match event {
            mouse::Event::ButtonPressed(Button::Left) => {
                if let Some(card) = card {
                    state.dragging_from = Some(card.node);
                    return Some(Action::request_redraw().and_capture());
                }
                Some(Action::publish(Message::ToggleMute(cable?)).and_capture())
            }
            mouse::Event::ButtonPressed(Button::Right) => {
                let message = match card {
                    Some(card) => Message::UnplugNode(card.node),
                    None => Message::Unplug(cable?),
                };
                Some(Action::publish(message).and_capture())
            }
            mouse::Event::WheelScrolled { delta } => {
                let lines = match delta {
                    ScrollDelta::Lines { y, .. } => *y,
                    ScrollDelta::Pixels { y, .. } => y / 40.0,
                };
                if let Some(cable) = cable {
                    return Some(
                        Action::publish(Message::ChangeGain(cable, lines * 0.1)).and_capture(),
                    );
                }
                let mut scroll = layout.scroll;
                if point.x < bounds.width / 2.0 {
                    scroll.sources -= lines * 40.0;
                } else {
                    scroll.dests -= lines * 40.0;
                }
                state.scroll = Layout::new(self.board, bounds.size(), scroll).scroll;
                Some(Action::request_redraw().and_capture())
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        state: &State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let layout = Layout::new(self.board, bounds.size(), state.scroll);
        let mouse = cursor.position_in(bounds);
        let hovered_card = mouse.and_then(|p| layout.card_at(p));
        let hovered_cable = mouse.and_then(|p| layout.cable_at(self.board, p));
        let drag = state
            .dragging_from
            .and_then(|id| layout.card(id))
            .zip(mouse);

        // Each geometry is drawn over the ones before it, including their text.
        let mut cards = Frame::new(renderer, bounds.size());
        for card in &layout.cards {
            let Some(node) = self.board.node(card.node) else {
                continue;
            };
            let hovered = hovered_card.is_some_and(|c| c.node == card.node);
            let is_target = hovered && drag.is_some_and(|(from, _)| from.side != card.side);
            draw_card(&mut cards, card, node, hovered, is_target);
        }

        let mut cables = Frame::new(renderer, bounds.size());
        for cable in self.board.cables() {
            if let Some(curve) = layout.curve(cable) {
                let hovered = drag.is_none() && hovered_cable == Some(cable.id);
                draw_cable(&mut cables, cable, &curve, hovered);
            }
        }
        if let Some((from, mouse)) = drag {
            let curve = match from.side {
                NodeSide::Source => Curve::between(from.jack, mouse),
                NodeSide::Destination => Curve::between(mouse, from.jack),
            };
            draw_curve(&mut cables, &curve, HIGHLIGHT, 7.0);
        }

        vec![cards.into_geometry(), cables.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        state: &State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if state.dragging_from.is_some() {
            return mouse::Interaction::Grabbing;
        }
        let Some(point) = cursor.position_in(bounds) else {
            return mouse::Interaction::default();
        };
        let layout = Layout::new(self.board, bounds.size(), state.scroll);
        if layout.card_at(point).is_some() {
            mouse::Interaction::Grab
        } else if layout.cable_at(self.board, point).is_some() {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }
}

impl Patchbay<'_> {
    fn drop_cable(&self, state: &State, size: Size, from: NodeId, point: Point) -> Option<Message> {
        let layout = Layout::new(self.board, size, state.scroll);
        let from = layout.card(from)?;
        let to = layout.card_at(point)?;
        let (source, dest) = match (from.side, to.side) {
            (NodeSide::Source, NodeSide::Destination) => (from.node, to.node),
            (NodeSide::Destination, NodeSide::Source) => (to.node, from.node),
            _ => return None,
        };
        Some(Message::Connect { source, dest })
    }
}

fn draw_card(frame: &mut Frame, card: &Card, node: &Node, hovered: bool, is_target: bool) {
    let (fill, border) = if is_target {
        (color!(0x2d3e52), HIGHLIGHT)
    } else if hovered {
        (color!(0x242a36), color!(0x52607a))
    } else {
        (color!(0x1c212a), color!(0x303846))
    };
    let area = card.bounds;
    let outline = Path::rounded_rectangle(area.position(), area.size(), 6.0.into());
    frame.fill(&outline, fill);
    frame.stroke(&outline, Stroke::default().with_color(border));

    // The jack is on the inner edge, and everything else keeps clear of it.
    let left = match card.side {
        NodeSide::Source => area.x + 12.0,
        NodeSide::Destination => area.x + 40.0,
    };
    let width = area.width - 52.0;

    let (badge, badge_color) = match node.kind {
        NodeKind::AppOutput => ("APP", color!(0x22d3ee)),
        NodeKind::HardwareInput => ("MIC", color!(0xf59e0b)),
        NodeKind::VirtualInput => ("V-IN", color!(0xa78bfa)),
        NodeKind::HardwareOutput => ("OUT", color!(0x34d399)),
        NodeKind::VirtualOutput => ("V-BUS", color!(0xf472b6)),
    };
    let badge_at = Point::new(left, area.y + 9.0);
    let badge_size = Size::new(44.0, 16.0);
    let badge_shape = Path::rounded_rectangle(badge_at, badge_size, 3.0.into());
    frame.fill(&badge_shape, badge_color.scale_alpha(0.2));
    frame.fill_text(Text {
        align_x: Horizontal::Center.into(),
        ..label(badge, badge_at + Vector::new(22.0, 8.0), 10.0, badge_color)
    });

    let detail = if node.kind == NodeKind::AppOutput {
        format!("Process {}", node.pid)
    } else {
        let default = if node.is_default { ", default" } else { "" };
        let format = node.format;
        format!("{} Hz, {} ch{default}", format.sample_rate, format.channels)
    };
    let name = shorten(&node.name, width - 52.0, 14.0);
    let name_at = Point::new(left + 52.0, area.y + 17.0);
    frame.fill_text(label(&name, name_at, 14.0, color!(0xebf0f8)));
    let detail_at = Point::new(left, area.y + 35.0);
    frame.fill_text(label(&detail, detail_at, 12.0, color!(0x8290a6)));

    let meter_at = Point::new(left, area.y + area.height - 11.0);
    let level = node.peak_level.clamp(0.0, 1.0);
    let level_color = if level > 0.85 {
        RED
    } else if level > 0.55 {
        color!(0xfacc15)
    } else {
        color!(0x34d399)
    };
    frame.fill_rectangle(meter_at, Size::new(width, 4.0), color!(0x0e1016));
    frame.fill_rectangle(meter_at, Size::new(width * level, 4.0), level_color);

    let hole = if is_target {
        HIGHLIGHT
    } else {
        color!(0x0c0e12)
    };
    for (radius, color) in [
        (10.5, color!(0x5a6272)),
        (8.0, color!(0x2a2f3a)),
        (4.5, hole),
    ] {
        frame.fill(&Path::circle(card.jack, radius), color);
    }
}

fn draw_cable(frame: &mut Frame, cable: &Cable, curve: &Curve, hovered: bool) {
    let color = if cable.muted {
        MUTED
    } else {
        CABLE_COLORS[usize::from(cable.color_index) % CABLE_COLORS.len()]
    };
    draw_curve(frame, curve, color, if hovered { 9.0 } else { 6.5 });

    if hovered || cable.muted || (cable.gain - 1.0).abs() > 0.001 {
        let (words, border) = if cable.muted {
            ("Muted".to_string(), RED)
        } else {
            (percent(cable), color)
        };
        let middle = curve.at(0.5);
        let size = Size::new(52.0, 20.0);
        let corner = middle - Vector::new(size.width / 2.0, size.height / 2.0);
        let pill = Path::rounded_rectangle(corner, size, 10.0.into());
        frame.fill(&pill, color!(0x101319));
        frame.stroke(&pill, Stroke::default().with_color(border));
        frame.fill_text(Text {
            align_x: Horizontal::Center.into(),
            ..label(&words, middle, 12.0, color!(0xf0f5ff))
        });
    }
}

fn draw_curve(frame: &mut Frame, curve: &Curve, color: Color, width: f32) {
    let path = |offset: f32| {
        let down = Vector::new(0.0, offset);
        Path::new(|p| {
            p.move_to(curve.from + down);
            p.bezier_curve_to(
                curve.control_a + down,
                curve.control_b + down,
                curve.to + down,
            );
        })
    };
    let mut line = |offset, color, width| {
        let stroke = Stroke {
            line_cap: stroke::LineCap::Round,
            ..Stroke::default().with_color(color).with_width(width)
        };
        frame.stroke(&path(offset), stroke);
    };
    line(4.0, Color::BLACK.scale_alpha(0.35), width + 2.0);
    line(0.0, color, width);
    line(-1.0, Color::WHITE.scale_alpha(0.3), width * 0.3);
    for end in [curve.from, curve.to] {
        frame.fill(&Path::circle(end, 5.2), color);
    }
}

/// Text that starts at `position` and is centred on it vertically.
fn label(content: &str, position: Point, size: f32, color: Color) -> Text {
    Text {
        content: content.into(),
        position,
        color,
        size: Pixels(size),
        align_y: Vertical::Center,
        ..Text::default()
    }
}

/// Cuts text that is likely to be wider than `width`. The canvas cannot measure text, so this goes by the size of
/// an average letter. (Clipping puts text in the wrong place with iced 0.14's software renderer.)
fn shorten(text: &str, width: f32, size: f32) -> String {
    let fits = (width / (size * 0.6)) as usize;
    if text.chars().count() <= fits {
        return text.into();
    }
    let start: String = text.chars().take(fits.saturating_sub(1)).collect();
    format!("{}…", start.trim_end())
}
