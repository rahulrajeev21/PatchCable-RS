//! Drives the window with simulated mouse input.

use iced::mouse::{Button, Event as Mouse, ScrollDelta};
use iced::widget::canvas;
use iced::{Event, Fill, Point, Size};
use iced_test::Simulator;

use patchcable_app::app::{App, Message};
use patchcable_app::demo::DemoBackend;
use patchcable_app::layout::{Layout, Scroll};
use patchcable_app::patchbay::Patchbay;
use patchcable_core::graph::NodeSide;

const SIZE: Size = Size::new(960.0, 500.0);

/// Moves to each point in turn, sends its events to the canvas, and applies what comes back.
fn mouse(app: &mut App<DemoBackend>, steps: &[(Point, Mouse)]) -> Vec<Message> {
    let patchbay = Patchbay {
        board: app.session.board(),
    };
    let element = canvas(patchbay).width(Fill).height(Fill);
    let mut simulator: Simulator<'_, Message> =
        Simulator::with_size(Default::default(), SIZE, element);
    for (point, event) in steps {
        simulator.point_at(*point);
        simulator.simulate([Event::Mouse(*event)]);
    }
    let messages: Vec<_> = simulator.into_messages().collect();
    for message in &messages {
        let _ = app.update(message.clone());
    }
    messages
}

fn jack(app: &App<DemoBackend>, name: &str, side: NodeSide) -> Point {
    let node = app.session.board().node_by_name(name, side).unwrap().id;
    Layout::new(app.session.board(), SIZE, Scroll::default())
        .card(node)
        .unwrap()
        .jack
}

fn drag(app: &mut App<DemoBackend>, from: Point, to: Point) {
    mouse(
        app,
        &[
            (from, Mouse::ButtonPressed(Button::Left)),
            (to, Mouse::CursorMoved { position: to }),
            (to, Mouse::ButtonReleased(Button::Left)),
        ],
    );
}

fn middle_of_cable(app: &App<DemoBackend>) -> Point {
    let layout = Layout::new(app.session.board(), SIZE, Scroll::default());
    layout
        .curve(&app.session.board().cables()[0])
        .unwrap()
        .at(0.5)
}

const MIC: &str = "Microphone (USB Audio)";
const SPEAKERS: &str = "Speakers (HD Audio)";

#[test]
fn drag_to_plug_then_use_the_cable() {
    let mut app = App::new(DemoBackend::default(), None);
    let mic = jack(&app, MIC, NodeSide::Source);
    let speakers = jack(&app, SPEAKERS, NodeSide::Destination);
    drag(&mut app, mic, speakers);
    assert_eq!(app.session.board().cables().len(), 1);

    let cable = middle_of_cable(&app);
    mouse(&mut app, &[(cable, Mouse::ButtonPressed(Button::Left))]);
    assert!(app.session.board().cables()[0].muted);

    let up = Mouse::WheelScrolled {
        delta: ScrollDelta::Lines { x: 0.0, y: 1.0 },
    };
    let down = Mouse::WheelScrolled {
        delta: ScrollDelta::Lines { x: 0.0, y: -1.0 },
    };
    mouse(&mut app, &[(cable, down)]);
    assert_eq!(app.session.board().cables()[0].gain, 0.9);
    mouse(&mut app, &[(cable, up)]);
    assert_eq!(app.session.board().cables()[0].gain, 1.0);

    mouse(&mut app, &[(cable, Mouse::ButtonPressed(Button::Right))]);
    assert!(app.session.board().cables().is_empty());
}

#[test]
fn plugging_works_backwards_but_not_between_two_sources() {
    let mut app = App::new(DemoBackend::default(), None);
    let mic = jack(&app, MIC, NodeSide::Source);
    let browser = jack(&app, "Browser", NodeSide::Source);
    let speakers = jack(&app, SPEAKERS, NodeSide::Destination);
    drag(&mut app, mic, browser);
    drag(&mut app, mic, Point::new(480.0, 480.0));
    assert!(app.session.board().cables().is_empty());
    drag(&mut app, speakers, mic);
    drag(&mut app, browser, speakers);
    assert_eq!(app.session.board().cables().len(), 2);

    mouse(&mut app, &[(speakers, Mouse::ButtonPressed(Button::Right))]);
    assert!(app.session.board().cables().is_empty());
}

#[test]
fn clear_button() {
    let mut app = App::new(DemoBackend::default(), None);
    let mic = jack(&app, MIC, NodeSide::Source);
    let speakers = jack(&app, SPEAKERS, NodeSide::Destination);
    drag(&mut app, mic, speakers);

    let mut simulator = iced_test::simulator(app.view());
    simulator.click("Clear cables").unwrap();
    let messages: Vec<_> = simulator.into_messages().collect();
    assert_eq!(messages, [Message::ClearCables]);
    let _ = app.update(Message::ClearCables);
    assert!(app.session.board().cables().is_empty());
}

#[test]
fn scrolling_stops_at_the_content() {
    let app = App::new(DemoBackend::default(), None);
    let far = Scroll {
        sources: 9999.0,
        dests: -50.0,
    };
    // Four sources fit in the tall window but not in the short one.
    assert_eq!(
        Layout::new(app.session.board(), SIZE, far).scroll,
        Scroll::default()
    );
    let short = Layout::new(app.session.board(), Size::new(960.0, 200.0), far);
    assert_eq!(
        short.scroll,
        Scroll {
            sources: 72.0,
            dests: 0.0
        }
    );
    let last = &short.cards[3].bounds;
    assert_eq!(last.y + last.height, 192.0);
}
