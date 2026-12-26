//! Drives the Slint window with simulated mouse input.

use std::path::PathBuf;

use i_slint_backend_testing::ElementHandle;
use slint::SharedString;
use slint::platform::{Key, PointerEventButton as Button, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, LogicalSize, Model};

use patchcable_app::demo::DemoBackend;
use patchcable_app::rack::{Point, Rack, Size};
use patchcable_app::session::Session;
use patchcable_app::slint_window::SlintWindow;
use patchcable_core::graph::{Cable, NodeSide};

const BROWSER: &str = "Browser";
const MIC: &str = "Microphone (USB Audio)";
const SPEAKERS: &str = "Speakers (HD Audio)";
const HEADPHONES: &str = "Kopfhörer (Écouteurs USB)";

/// The height of the header. Mouse events count from the top of the window, and `Rack` from below the header.
const HEADER: f32 = 52.0;

struct Rig(SlintWindow<DemoBackend>);

impl Rig {
    fn new() -> Self {
        Self::with_preset(None)
    }

    fn with_preset(file: Option<PathBuf>) -> Self {
        i_slint_backend_testing::init_no_event_loop();
        let session = Session::new(DemoBackend::default(), file, "Hint");
        let rig = Self(SlintWindow::new(session, "Test").unwrap());
        rig.0.window.show().unwrap();
        rig.resize(1180.0, 760.0);
        rig
    }

    fn resize(&self, width: f32, height: f32) {
        let window = self.0.window.window();
        window.set_size(LogicalSize::new(width, height));
        let size = LogicalSize::new(width, height);
        window.dispatch_event(WindowEvent::Resized { size });
        self.0.window.invoke_resized();
    }

    fn rack(&self) -> Rack {
        let window = &self.0.window;
        let size = Size {
            width: window.get_rack_width(),
            height: window.get_rack_height(),
        };
        self.0
            .with_session(|s| Rack::new(s.board(), size, 0.0, 0.0))
    }

    fn cables(&self) -> Vec<Cable> {
        self.0.with_session(|s| s.board().cables().to_vec())
    }

    /// The names at both ends of each cable.
    fn patched(&self) -> Vec<(String, String)> {
        self.0.with_session(|s| {
            let name = |id| s.board().node(id).unwrap().name.clone();
            let cables = s.board().cables().iter();
            cables.map(|c| (name(c.source), name(c.dest))).collect()
        })
    }

    fn status(&self) -> String {
        self.0.window.get_status().into()
    }

    fn send(&self, event: WindowEvent) {
        self.0.window.window().dispatch_event(event);
    }

    fn move_to(&self, at: Point) {
        let position = LogicalPosition::new(at.x, at.y + HEADER);
        self.send(WindowEvent::PointerMoved { position });
    }

    fn press(&self, at: Point, button: Button) {
        self.move_to(at);
        let position = LogicalPosition::new(at.x, at.y + HEADER);
        self.send(WindowEvent::PointerPressed { position, button });
    }

    fn release(&self, at: Point, button: Button) {
        self.move_to(at);
        let position = LogicalPosition::new(at.x, at.y + HEADER);
        self.send(WindowEvent::PointerReleased { position, button });
    }

    fn click(&self, at: Point, button: Button) {
        self.press(at, button);
        self.release(at, button);
    }

    fn drag(&self, from: Point, to: Point) {
        self.press(from, Button::Left);
        self.release(to, Button::Left);
    }

    fn scroll(&self, at: Point, delta_y: f32) {
        self.move_to(at);
        self.send(WindowEvent::PointerScrolled {
            position: LogicalPosition::new(at.x, at.y + HEADER),
            delta_x: 0.0,
            delta_y,
        });
    }

    /// A place on the card that has no plug.
    fn card(&self, name: &str, side: NodeSide) -> Point {
        let node = self
            .0
            .with_session(|s| s.board().node_by_name(name, side).unwrap().id);
        let corner = self.rack().card(node).unwrap().corner;
        let inside = match side {
            NodeSide::Source => 60.0,
            NodeSide::Destination => 200.0,
        };
        Point::new(corner.x + inside, corner.y + 20.0)
    }

    fn plug(&self, source: &str, dest: &str) {
        let from = self.card(source, NodeSide::Source);
        self.drag(from, self.card(dest, NodeSide::Destination));
    }

    /// Where the plugs of a cable are: at its source, and at its destination.
    fn plugs(&self, cable: usize) -> (Point, Point) {
        let curve = self.rack().cables[cable].1;
        (curve.from, curve.to)
    }

    fn press_keys(&self, keys: &[SharedString]) {
        for text in keys.iter().cloned() {
            self.send(WindowEvent::KeyPressed { text });
        }
        for text in keys.iter().rev().cloned() {
            self.send(WindowEvent::KeyReleased { text });
        }
    }

    fn element(&self, label: &str) -> ElementHandle {
        ElementHandle::find_by_accessible_label(&self.0.window, label)
            .next()
            .unwrap_or_else(|| panic!("nothing is called {label}"))
    }
}

fn names(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    let owned = pairs.iter().map(|(a, b)| (a.to_string(), b.to_string()));
    owned.collect()
}

/// An empty place between the lists, above the cables.
const NOWHERE: Point = Point::new(590.0, 20.0);

#[test]
fn drag_to_plug_then_use_the_cable() {
    let rig = Rig::new();
    rig.plug(MIC, SPEAKERS);
    assert_eq!(rig.patched(), names(&[(MIC, SPEAKERS)]));

    let middle = rig.rack().cables[0].1.at(0.5);
    rig.click(middle, Button::Left);
    assert!(rig.cables()[0].muted);
    rig.scroll(middle, -60.0);
    assert_eq!(rig.cables()[0].gain, 0.9);
    // A trackpad sends many small steps.
    for _ in 0..60 {
        rig.scroll(middle, 1.0);
    }
    assert!((rig.cables()[0].gain - 1.0).abs() < 0.011);
    rig.click(middle, Button::Right);
    assert!(rig.cables().is_empty());
}

#[test]
fn plugging_works_backwards_but_not_between_two_sources() {
    let rig = Rig::new();
    rig.drag(
        rig.card(MIC, NodeSide::Source),
        rig.card(BROWSER, NodeSide::Source),
    );
    rig.drag(rig.card(MIC, NodeSide::Source), NOWHERE);
    assert!(rig.cables().is_empty());
    rig.drag(
        rig.card(SPEAKERS, NodeSide::Destination),
        rig.card(MIC, NodeSide::Source),
    );
    assert_eq!(rig.patched(), names(&[(MIC, SPEAKERS)]));
}

#[test]
fn a_plug_moves_to_another_jack() {
    let rig = Rig::new();
    rig.plug(BROWSER, SPEAKERS);
    let middle = rig.rack().cables[0].1.at(0.5);
    rig.scroll(middle, -300.0);

    let (_, dest) = rig.plugs(0);
    rig.drag(dest, rig.card(HEADPHONES, NodeSide::Destination));
    assert_eq!(rig.patched(), names(&[(BROWSER, HEADPHONES)]));
    assert_eq!(rig.cables()[0].gain, 0.5);
    assert_eq!(rig.status(), format!("Moved a cable to {HEADPHONES}"));

    let (source, _) = rig.plugs(0);
    rig.drag(source, rig.card(MIC, NodeSide::Source));
    assert_eq!(rig.patched(), names(&[(MIC, HEADPHONES)]));
}

#[test]
fn a_plug_follows_the_mouse_and_its_jack_lights_up() {
    let rig = Rig::new();
    rig.plug(BROWSER, SPEAKERS);
    let (_, dest) = rig.plugs(0);
    rig.press(dest, Button::Left);
    let over = rig.card(HEADPHONES, NodeSide::Destination);
    rig.move_to(over);

    assert!(rig.0.window.get_has_loose());
    let cable = rig.0.window.get_loose();
    assert_eq!((cable.to_x, cable.to_y), (over.x, over.y));
    let cards = rig.0.window.get_cards();
    let lit: Vec<_> = cards.iter().filter(|c| c.target).map(|c| c.name).collect();
    assert_eq!(lit, [HEADPHONES]);
    // Nothing changes until the plug is dropped.
    assert_eq!(rig.patched(), names(&[(BROWSER, SPEAKERS)]));
}

#[test]
fn a_plug_dropped_elsewhere() {
    let rig = Rig::new();
    rig.plug(BROWSER, SPEAKERS);
    let stays = names(&[(BROWSER, SPEAKERS)]);
    let (_, dest) = rig.plugs(0);

    rig.click(dest, Button::Left);
    assert_eq!(rig.patched(), stays, "a click");
    rig.drag(dest, rig.card(SPEAKERS, NodeSide::Destination));
    assert_eq!(rig.patched(), stays, "its own jack");
    rig.drag(dest, rig.card(MIC, NodeSide::Source));
    assert_eq!(rig.patched(), stays, "a jack for the other end");
    rig.drag(dest, Point::new(590.0, -20.0));
    assert_eq!(rig.patched(), stays, "outside the patchbay");

    rig.drag(dest, NOWHERE);
    assert!(rig.cables().is_empty());
}

#[test]
fn each_plug_in_a_shared_jack_can_be_grabbed() {
    let rig = Rig::new();
    rig.plug(BROWSER, SPEAKERS);
    rig.plug(MIC, SPEAKERS);
    let (_, second) = rig.plugs(1);
    rig.drag(second, rig.card(HEADPHONES, NodeSide::Destination));
    let expected = names(&[(BROWSER, SPEAKERS), (MIC, HEADPHONES)]);
    assert_eq!(rig.patched(), expected);

    // That cable exists already, so the plug goes back.
    rig.plug(MIC, SPEAKERS);
    let (_, third) = rig.plugs(2);
    rig.drag(third, rig.card(HEADPHONES, NodeSide::Destination));
    assert_eq!(rig.cables().len(), 3);
    assert_eq!(
        rig.status(),
        format!("There is already a cable to {HEADPHONES}")
    );

    rig.click(rig.card(SPEAKERS, NodeSide::Destination), Button::Right);
    assert_eq!(rig.patched(), names(&[(MIC, HEADPHONES)]));
}

#[test]
fn knob_and_buttons() {
    let rig = Rig::new();
    rig.plug(BROWSER, SPEAKERS);

    let knob = rig.element(&format!("Gain of {BROWSER} to {SPEAKERS}"));
    let (at, size) = (knob.absolute_position(), knob.size());
    let middle = Point::new(at.x + size.width / 2.0, at.y + size.height / 2.0 - HEADER);
    rig.drag(middle, Point::new(middle.x, middle.y - 40.0));
    assert_eq!(rig.cables()[0].gain, 1.5);
    rig.click(middle, Button::Left);
    rig.click(middle, Button::Left);
    assert_eq!(rig.cables()[0].gain, 1.0);

    rig.element(&format!("Mute {BROWSER} to {SPEAKERS}"))
        .mock_single_click(Button::Left);
    assert!(rig.cables()[0].muted);

    rig.element("Clear cables").mock_single_click(Button::Left);
    assert!(rig.cables().is_empty());
}

#[test]
fn long_lists_scroll_and_stop_at_the_end() {
    let rig = Rig::new();
    let top = |rig: &Rig| rig.0.window.get_cards().row_data(0).unwrap().y;
    let over = Point::new(100.0, 50.0);
    rig.scroll(over, -500.0);
    assert_eq!(top(&rig), 12.0, "everything fits");

    rig.resize(900.0, 480.0);
    rig.scroll(over, -5000.0);
    let space = rig.0.window.get_rack_height();
    assert_eq!(top(&rig), 12.0 - (4.0 * 96.0 + 12.0 - space));
    rig.scroll(over, 5000.0);
    assert_eq!(top(&rig), 12.0);
}

#[test]
fn help_opens_closes_and_covers_the_window() {
    let rig = Rig::new();
    rig.plug(BROWSER, SPEAKERS);
    let help = || rig.0.window.get_show_help();
    rig.element("Help").mock_single_click(Button::Left);
    assert!(help());
    rig.element("Close").mock_single_click(Button::Left);
    assert!(!help());

    // A click beside the help closes it, and does not reach the cable underneath.
    rig.press_keys(&[Key::F1.into()]);
    assert!(help());
    let end = rig.card(SPEAKERS, NodeSide::Destination);
    rig.click(Point::new(end.x, 10.0), Button::Right);
    assert!(help());
    rig.scroll(end, -60.0);
    rig.click(Point::new(end.x, -45.0), Button::Left);
    assert!(!help());
    assert_eq!(rig.patched(), names(&[(BROWSER, SPEAKERS)]));
}

#[test]
fn keyboard_shortcuts() {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("slint_shortcuts");
    let _ = std::fs::remove_dir_all(&folder);
    let rig = Rig::with_preset(Some(folder.join("test.preset")));
    rig.plug(BROWSER, SPEAKERS);

    // Slint calls the Cmd key `Control` on macOS.
    let command = || Key::Control.into();
    rig.press_keys(&["s".into()]);
    assert!(rig.status().starts_with("Patched"));
    rig.press_keys(&[command(), "s".into()]);
    assert_eq!(rig.status(), "Saved 1 cable(s)");
    rig.element("Clear cables").mock_single_click(Button::Left);
    rig.press_keys(&[command(), "l".into()]);
    assert_eq!(rig.patched(), names(&[(BROWSER, SPEAKERS)]));

    for refresh in ["r".into(), Key::F5.into()] {
        rig.press_keys(&[command(), "l".into()]);
        rig.press_keys(&[refresh]);
        assert_eq!(rig.status(), "Looked for devices and apps");
    }
    let help = || rig.0.window.get_show_help();
    // Cmd+H hides an app on macOS.
    rig.press_keys(&[command(), "h".into()]);
    assert!(!help());
    rig.press_keys(&["h".into()]);
    assert!(help());
    rig.press_keys(&[Key::Escape.into()]);
    assert!(!help());
}

#[test]
fn escape_puts_a_held_plug_back() {
    let rig = Rig::new();
    rig.plug(BROWSER, SPEAKERS);
    let (_, dest) = rig.plugs(0);
    rig.press(dest, Button::Left);
    rig.move_to(NOWHERE);
    rig.press_keys(&[Key::Escape.into()]);
    rig.release(NOWHERE, Button::Left);
    assert_eq!(rig.patched(), names(&[(BROWSER, SPEAKERS)]));
}

#[test]
fn the_window_cannot_hide_without_a_tray_icon() {
    let rig = Rig::new();
    let window = rig.0.window.window();
    let button = ElementHandle::find_by_accessible_label(&rig.0.window, "Hide window").next();
    assert!(button.is_none());
    rig.0.window.invoke_hide_window();
    assert!(window.is_visible() && !window.is_minimized());

    rig.0.window.set_has_tray(true);
    rig.0.window.invoke_hide_window();
    assert!(!window.is_visible() || window.is_minimized());
    rig.0.window.invoke_show_window();
    assert!(window.is_visible() && !window.is_minimized());
}
