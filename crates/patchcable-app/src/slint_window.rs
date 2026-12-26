//! The Slint window: handles the mouse and gives `ui/window.slint` what to draw.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use slint::platform::Key;
use slint::winit_030::winit::event::{ElementState, KeyEvent, WindowEvent};
use slint::winit_030::winit::keyboard::{Key as WinitKey, KeyCode, ModifiersState, PhysicalKey};
use slint::winit_030::{EventResult, WinitWindowAccessor};
use slint::{
    CloseRequestResponse, Color, ComponentHandle, Model, ModelRc, PlatformError, Timer, TimerMode,
    VecModel,
};

use patchcable_core::backend::AudioBackend;
use patchcable_core::graph::{Cable, CableId, Node, NodeId, NodeKind, NodeSide};

use crate::rack::{Card, Curve, Plug, Point, Rack, Scroll, Size};
use crate::session::{FRAME, REFRESH_EVERY, Session};
use crate::tray::{self, Tray};

slint::include_modules!();

const CABLE_COLORS: [u32; 6] = [0x22b8d3, 0xf5a020, 0x2fc486, 0xe85fa8, 0x9b7bf5, 0xf25c70];
const NEW_CABLE: u32 = 0x38bdf8;
const MUTED: u32 = 0x666b75;
/// The mouse must move this far before a plug comes out of its jack.
const PULL: f32 = 5.0;
/// Slint reports one step of a mouse wheel as this many pixels.
const WHEEL_STEP: f32 = 60.0;
/// The width of a cable's panel at the bottom, with its gap. `ui/window.slint` has the same number.
const STRIP_PANEL: f32 = 232.0;

/// What the footer says at first.
pub const HINT: &str = "Drag between cards to plug in. Pull out a plug to move it. On a cable: click to mute, scroll for gain, right-click to unplug.";

/// What the mouse is dragging.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Held {
    /// A new cable, from this device or app.
    NewCable(NodeId),
    /// An end of a cable. It is out of its jack once the mouse has moved.
    Plug { plug: Plug, start: Point, out: bool },
}

struct Patchbay<B: AudioBackend> {
    session: Session<B>,
    size: Size,
    /// `None` while the mouse is somewhere else.
    mouse: Option<Point>,
    held: Option<Held>,
    sources: f32,
    dests: f32,
    strip: f32,
    /// Gain changes too small to apply yet. Without this, slow scrolling would do nothing.
    gain_rest: f32,
    show_help: bool,
    tray: Option<Tray>,
}

impl<B: AudioBackend> Patchbay<B> {
    fn rack(&self) -> Rack {
        Rack::new(self.session.board(), self.size, self.sources, self.dests)
    }

    fn pressed(&mut self, point: Point, right: bool) {
        self.mouse = Some(point);
        let rack = self.rack();
        let plug = rack.plug_at(point);
        let card = rack.card_at(point).map(|c| c.node);
        let cable = rack.cable_at(point);
        if right {
            self.held = None;
            match (plug.map(|p| p.cable).or(cable), card) {
                (Some(cable), _) => self.session.unplug(cable),
                (None, Some(node)) => self.session.unplug_node(node),
                (None, None) => {}
            }
        } else if let Some(plug) = plug {
            let start = point;
            self.held = Some(Held::Plug {
                plug,
                start,
                out: false,
            });
        } else if let Some(node) = card {
            self.held = Some(Held::NewCable(node));
        } else if let Some(cable) = cable {
            self.session.toggle_mute(cable);
        }
    }

    fn moved(&mut self, point: Point) {
        self.mouse = Some(point);
        if let Some(Held::Plug { start, out, .. }) = &mut self.held {
            *out |= start.distance(point) >= PULL;
        }
    }

    fn released(&mut self, point: Point) {
        self.moved(point);
        let Some(held) = self.held.take() else {
            return;
        };
        let target = self.target(held, point);
        match held {
            Held::NewCable(from) => {
                let (Some(to), Some(node)) = (target, self.session.board().node(from)) else {
                    return;
                };
                match node.side() {
                    NodeSide::Source => self.session.connect(from, to),
                    NodeSide::Destination => self.session.connect(to, from),
                }
            }
            Held::Plug { out: false, .. } => {}
            Held::Plug { plug, .. } => {
                if let Some(to) = target {
                    self.session.move_cable(plug.cable, to);
                } else if self.inside(point) && self.rack().card_at(point).is_none() {
                    self.session.unplug(plug.cable);
                }
                // Dropped on a card that it does not fit, or outside: the plug goes back.
            }
        }
    }

    /// The device or app that takes what is held, if it is dropped at `point`.
    fn target(&self, held: Held, point: Point) -> Option<NodeId> {
        let side = match held {
            Held::NewCable(from) => match self.session.board().node(from)?.side() {
                NodeSide::Source => NodeSide::Destination,
                NodeSide::Destination => NodeSide::Source,
            },
            Held::Plug { out: false, .. } => return None,
            Held::Plug { plug, .. } => plug.side,
        };
        let rack = self.rack();
        let card = rack.card_at(point).filter(|_| self.inside(point))?;
        (card.side == side).then_some(card.node)
    }

    fn inside(&self, point: Point) -> bool {
        (0.0..=self.size.width).contains(&point.x) && (0.0..=self.size.height).contains(&point.y)
    }

    fn left(&mut self) {
        self.mouse = None;
        self.held = None;
    }

    /// `text` is the key's letter, or Slint's code for a key such as F1. `command` is Cmd on macOS and Ctrl elsewhere.
    fn key(&mut self, text: &str, command: bool, other_modifier: bool) {
        let mut letters = text.chars();
        let (Some(key), None, false) = (letters.next(), letters.next(), other_modifier) else {
            return;
        };
        match (key.to_ascii_lowercase(), command) {
            ('s', true) => self.session.save_preset(),
            ('l', true) => self.session.load_preset(),
            ('h', false) => self.show_help = !self.show_help,
            ('r', false) => self.session.refresh(),
            (_, true) => {}
            (key, false) if key == char::from(Key::F1) => self.show_help = !self.show_help,
            (key, false) if key == char::from(Key::F5) => self.session.refresh(),
            (key, false) if key == char::from(Key::Escape) => {
                self.held = None;
                self.show_help = false;
            }
            _ => {}
        }
    }

    fn wheel(&mut self, point: Point, delta: f32) {
        self.mouse = Some(point);
        let rack = self.rack();
        if let Some(cable) = rack.cable_at(point) {
            self.turn(cable, delta / WHEEL_STEP * 0.1);
        } else if point.x < self.size.width / 2.0 {
            self.sources = rack.sources.offset - delta;
        } else {
            self.dests = rack.dests.offset - delta;
        }
        // Do not remember a position past the end of the list.
        let rack = self.rack();
        (self.sources, self.dests) = (rack.sources.offset, rack.dests.offset);
    }

    fn strip(&self) -> Scroll {
        let content = self.session.board().cables().len() as f32 * STRIP_PANEL + 36.0;
        Scroll::new(self.strip, content, self.size.width)
    }

    fn cable_at_index(&self, index: i32) -> Option<&Cable> {
        let cables = self.session.board().cables();
        cables.get(usize::try_from(index).ok()?)
    }

    fn turn(&mut self, cable: CableId, change: f32) {
        self.gain_rest += change;
        let whole = (self.gain_rest * 100.0).trunc() / 100.0;
        if whole != 0.0 {
            self.gain_rest -= whole;
            self.session.change_gain(cable, whole);
        }
    }

    fn show(&self, window: &AppWindow) {
        let board = self.session.board();
        let rack = self.rack();
        let mouse = self.mouse.filter(|p| self.inside(*p));
        let target = self.held.zip(mouse).and_then(|(h, p)| self.target(h, p));
        let hover = mouse.filter(|_| self.held.is_none());
        let hot_plug = hover.and_then(|p| rack.plug_at(p));
        let hot_cable = hover.and_then(|p| rack.cable_at(p));

        let cards = rack.cards.iter().filter_map(|card| {
            let node = board.node(card.node)?;
            Some(card_view(card, node, target == Some(card.node)))
        });
        update(window.get_cards(), cards.collect(), |rows| {
            window.set_cards(rows)
        });

        let name = |id| board.node(id).map_or("", |n| n.name.as_str());
        let held = match self.held {
            Some(Held::Plug { plug, out, .. }) => Some((plug, out)),
            _ => None,
        };
        let cables = rack.cables.iter().filter_map(|(id, curve)| {
            let cable = board.cable(*id)?;
            let held = held.filter(|(plug, _)| plug.cable == *id);
            let hot = held
                .map(|(plug, _)| plug)
                .or(hot_plug)
                .filter(|p| p.cable == *id);
            let color = CABLE_COLORS[usize::from(cable.color_index) % CABLE_COLORS.len()];
            Some(CableView {
                hot: hot_cable == Some(*id),
                hot_from: hot.is_some_and(|p| p.side == NodeSide::Source),
                hot_to: hot.is_some_and(|p| p.side == NodeSide::Destination),
                muted: cable.muted,
                gain: cable.gain,
                source: name(cable.source).into(),
                dest: name(cable.dest).into(),
                held: held.is_some_and(|(_, out)| out),
                ..cable_view(curve, if cable.muted { MUTED } else { color })
            })
        });
        let cables: Vec<_> = cables.collect();
        let pulled = cables.iter().find(|c| c.held).cloned();
        update(window.get_cables(), cables, |rows| window.set_cables(rows));

        let peak = |id| board.node(id).map_or(0.0, |n| n.peak_level);
        let levels = rack.cards.iter().map(|c| lit(peak(c.node), 22.0));
        update(window.get_card_levels(), levels.collect(), |rows| {
            window.set_card_levels(rows)
        });
        let levels = board.cables().iter().map(|c| {
            let level = if c.muted {
                0.0
            } else {
                peak(c.source) * c.gain
            };
            lit(level, 14.0)
        });
        update(window.get_cable_levels(), levels.collect(), |rows| {
            window.set_cable_levels(rows)
        });

        // The cable that hangs from the mouse.
        let loose = self.mouse.and_then(|mouse| match self.held? {
            Held::NewCable(from) => {
                let card = rack.card(from)?;
                let curve = match card.side {
                    NodeSide::Source => Curve::between(card.jack, mouse),
                    NodeSide::Destination => Curve::between(mouse, card.jack),
                };
                Some(cable_view(&curve, NEW_CABLE))
            }
            Held::Plug { plug, .. } => {
                let mut view = pulled?;
                let (_, curve) = rack.cables.iter().find(|(id, _)| *id == plug.cable)?;
                let curve = match plug.side {
                    NodeSide::Source => Curve::between(mouse, curve.to),
                    NodeSide::Destination => Curve::between(curve.from, mouse),
                };
                place(&mut view, &curve);
                Some(view)
            }
        });
        window.set_has_loose(loose.is_some());
        window.set_loose(loose.unwrap_or_default());

        let on_card = || hover.is_some_and(|p| rack.card_at(p).is_some());
        window.set_pointer(if self.held.is_some() {
            Pointer::Holding
        } else if hot_plug.is_some() || on_card() {
            Pointer::CanGrab
        } else if hot_cable.is_some() {
            Pointer::OnCable
        } else {
            Pointer::Normal
        });

        window.set_source_scroll(scroll_view(rack.sources, self.size.height));
        window.set_dest_scroll(scroll_view(rack.dests, self.size.height));
        window.set_strip_scroll(scroll_view(self.strip(), self.size.width));
        window.set_strip_x(-self.strip().offset);
        window.set_status(self.session.status().into());
        window.set_show_help(self.show_help);
        window.set_has_tray(self.tray.is_some());
        window.set_counts(self.session.counts().into());
    }
}

fn rgb(color: u32) -> Color {
    Color::from_argb_encoded(0xff00_0000 | color)
}

/// Rounds a level up to whole meter segments, so that a change too small to see does not redraw the window.
fn lit(level: f32, segments: f32) -> f32 {
    (level.clamp(0.0, 1.0) * segments).ceil() / segments
}

fn scroll_view(scroll: Scroll, space: f32) -> ScrollView {
    let content = scroll.content.max(space).max(1.0);
    ScrollView {
        start: scroll.offset / content,
        size: space / content,
    }
}

fn card_view(card: &Card, node: &Node, target: bool) -> CardView {
    let (badge, tint) = match node.kind {
        NodeKind::AppOutput => ("APP", 0x22d3ee),
        NodeKind::HardwareInput => ("MIC", 0xf59e0b),
        NodeKind::VirtualInput => ("V-IN", 0xa78bfa),
        NodeKind::HardwareOutput => ("OUT", 0x34d399),
        NodeKind::VirtualOutput => ("V-BUS", 0xf472b6),
    };
    let detail = if node.kind == NodeKind::AppOutput {
        format!("Process {}", node.pid)
    } else {
        let default = if node.is_default { ", default" } else { "" };
        let format = node.format;
        format!("{} Hz, {} ch{default}", format.sample_rate, format.channels)
    };
    CardView {
        name: node.name.as_str().into(),
        detail: detail.into(),
        badge: badge.into(),
        tint: rgb(tint),
        source: card.side == NodeSide::Source,
        x: card.corner.x,
        y: card.corner.y,
        width: card.size.width,
        height: card.size.height,
        jack_x: card.jack.x,
        jack_y: card.jack.y,
        target,
    }
}

fn cable_view(curve: &Curve, tint: u32) -> CableView {
    let mut view = CableView {
        tint: rgb(tint),
        ..CableView::default()
    };
    place(&mut view, curve);
    view
}

fn place(view: &mut CableView, curve: &Curve) {
    (view.from_x, view.from_y) = (curve.from.x, curve.from.y);
    (view.a_x, view.a_y) = (curve.control_a.x, curve.control_a.y);
    (view.b_x, view.b_y) = (curve.control_b.x, curve.control_b.y);
    (view.to_x, view.to_y) = (curve.to.x, curve.to.y);
}

/// Changes only the rows that differ. A new model would rebuild everything drawn from it, which is slow, and would
/// drop a knob in the middle of a turn.
fn update<T: Clone + PartialEq + 'static>(
    old: ModelRc<T>,
    new: Vec<T>,
    replace: impl FnOnce(ModelRc<T>),
) {
    if old.row_count() != new.len() {
        return replace(ModelRc::new(VecModel::from(new)));
    }
    for (i, row) in new.into_iter().enumerate() {
        if old.row_data(i).as_ref() != Some(&row) {
            old.set_row_data(i, row);
        }
    }
}

impl<B: AudioBackend + 'static> Drop for SlintWindow<B> {
    fn drop(&mut self) {
        // Slint keeps a window for as long as it is shown, and the window keeps the engine.
        let _ = self.window.hide();
    }
}

/// The Latin letter at this key's place, if the key types something in another alphabet.
fn latin(event: &KeyEvent) -> Option<&'static str> {
    let WinitKey::Character(typed) = &event.logical_key else {
        return None;
    };
    if typed.is_ascii() || event.repeat || event.state != ElementState::Pressed {
        return None;
    }
    match event.physical_key {
        PhysicalKey::Code(KeyCode::KeyH) => Some("h"),
        PhysicalKey::Code(KeyCode::KeyL) => Some("l"),
        PhysicalKey::Code(KeyCode::KeyR) => Some("r"),
        PhysicalKey::Code(KeyCode::KeyS) => Some("s"),
        _ => None,
    }
}

type Change<'a, B> = &'a mut dyn FnMut(&mut Patchbay<B>);

/// The window and what it shows.
pub struct SlintWindow<B: AudioBackend + 'static> {
    pub window: AppWindow,
    patchbay: Rc<RefCell<Patchbay<B>>>,
    // Updates the meters for as long as it lives.
    ticks: Rc<Timer>,
}

impl<B: AudioBackend + 'static> SlintWindow<B> {
    pub fn new(session: Session<B>, title: &str) -> Result<Self, PlatformError> {
        let window = AppWindow::new()?;
        window.set_app_title(title.into());
        let patchbay = Rc::new(RefCell::new(Patchbay {
            session,
            size: Size::default(),
            mouse: None,
            held: None,
            sources: 0.0,
            dests: 0.0,
            strip: 0.0,
            gain_rest: 0.0,
            show_help: false,
            tray: None,
        }));
        let this = Self {
            window,
            patchbay,
            ticks: Rc::new(Timer::default()),
        };
        this.set_help();
        this.connect_callbacks();
        this.handler()(&mut |_| {});
        Ok(this)
    }

    /// Shows the window with its tray icon, and returns when the user quits.
    pub fn run(&self) -> Result<(), PlatformError> {
        self.window.window().on_close_requested(|| {
            let _ = slint::quit_event_loop();
            CloseRequestResponse::KeepWindowShown
        });

        // macOS and Windows need the icon to be created after the app has started.
        let act = self.handler();
        Timer::single_shot(Duration::ZERO, move || {
            let tray = Tray::new().inspect_err(|error| eprintln!("No tray icon: {error}"));
            let mut tray = tray.ok();
            act(&mut |p| p.tray = tray.take());
        });
        let window = self.window.as_weak();
        tray::listen(move |action| {
            let _ = match action {
                tray::Action::Show => window.upgrade_in_event_loop(|w| w.invoke_show_window()),
                tray::Action::Quit => slint::quit_event_loop(),
            };
        });

        self.listen_for_other_alphabets();
        self.window.show()?;
        // Hiding the window must not quit, because the cables keep working.
        slint::run_event_loop_until_quit()
    }

    /// Slint gives the letter that a key types. On a keyboard for another alphabet, such as Cyrillic, shortcuts go by
    /// the key's place on the keyboard instead.
    fn listen_for_other_alphabets(&self) {
        let window = self.window.as_weak();
        let mut modifiers = ModifiersState::empty();
        self.window.window().on_winit_window_event(move |_, event| {
            match event {
                WindowEvent::ModifiersChanged(now) => modifiers = now.state(),
                WindowEvent::KeyboardInput { event, .. } => {
                    if let (Some(letter), Some(window)) = (latin(event), window.upgrade()) {
                        let command = if cfg!(target_os = "macos") {
                            ModifiersState::SUPER
                        } else {
                            ModifiersState::CONTROL
                        };
                        let other = !(modifiers - command).is_empty();
                        window.invoke_key(letter.into(), modifiers.contains(command), other);
                    }
                }
                _ => {}
            }
            EventResult::Propagate
        });
    }

    /// Lets tests look at the session.
    pub fn with_session<T>(&self, look: impl FnOnce(&Session<B>) -> T) -> T {
        look(&self.patchbay.borrow().session)
    }

    /// Returns a function that changes the patchbay and then shows the result. Every callback goes through it.
    fn handler(&self) -> impl Fn(Change<'_, B>) + 'static {
        let (patchbay, window) = (self.patchbay.clone(), self.window.as_weak());
        let ticks = Rc::downgrade(&self.ticks);
        move |change| {
            let Some(window) = window.upgrade() else {
                return;
            };
            let mut patchbay = patchbay.borrow_mut();
            patchbay.size = Size {
                width: window.get_rack_width(),
                height: window.get_rack_height(),
            };
            change(&mut patchbay);
            patchbay.show(&window);
            // Only tick fast while there are meters to see.
            let seen = window.window().is_visible() && !window.window().is_minimized();
            let every = if seen && !patchbay.session.board().cables().is_empty() {
                FRAME
            } else {
                REFRESH_EVERY
            };
            if let Some(ticks) = ticks.upgrade().filter(|t| t.interval() != every) {
                ticks.set_interval(every);
            }
        }
    }

    fn set_help(&self) {
        let (command, place) = if cfg!(target_os = "macos") {
            ("Cmd", "menu bar")
        } else {
            ("Ctrl", "tray")
        };
        self.window.set_help_command(command.into());
        let note = format!(
            "Hide window keeps your cables working. Click the PatchCable icon in the {place} to come back."
        );
        self.window.set_help_note(note.into());
        if let Some(file) = self.patchbay.borrow().session.preset_file() {
            let file = format!("Saved cables: {}", file.display());
            self.window.set_help_file(file.into());
        }
    }

    fn connect_callbacks(&self) {
        let window = &self.window;
        let act = self.handler();
        self.ticks
            .start(TimerMode::Repeated, REFRESH_EVERY, move || {
                act(&mut |p| p.session.tick())
            });

        let act = self.handler();
        window.on_resized(move || act(&mut |_| {}));
        let act = self.handler();
        window.on_pressed(move |x, y, right| act(&mut |p| p.pressed(Point::new(x, y), right)));
        let act = self.handler();
        window.on_moved(move |x, y| act(&mut |p| p.moved(Point::new(x, y))));
        let act = self.handler();
        window.on_released(move |x, y| act(&mut |p| p.released(Point::new(x, y))));
        let act = self.handler();
        window.on_left(move || act(&mut |p| p.left()));
        let act = self.handler();
        window.on_wheel(move |x, y, delta| act(&mut |p| p.wheel(Point::new(x, y), delta)));
        let act = self.handler();
        window.on_strip_wheel(move |delta| {
            act(&mut |p| {
                p.strip -= delta;
                p.strip = p.strip().offset;
            })
        });

        let act = self.handler();
        window.on_knob_turned(move |i, change| {
            act(&mut |p| {
                if let Some(cable) = p.cable_at_index(i).map(|c| c.id) {
                    p.turn(cable, change);
                }
            })
        });
        let act = self.handler();
        window.on_knob_reset(move |i| {
            act(&mut |p| {
                if let Some((cable, gain)) = p.cable_at_index(i).map(|c| (c.id, c.gain)) {
                    p.gain_rest = 0.0;
                    p.session.change_gain(cable, 1.0 - gain);
                }
            })
        });
        let act = self.handler();
        window.on_mute_clicked(move |i| {
            act(&mut |p| {
                if let Some(cable) = p.cable_at_index(i).map(|c| c.id) {
                    p.session.toggle_mute(cable);
                }
            })
        });
        let act = self.handler();
        window.on_save(move || act(&mut |p| p.session.save_preset()));
        let act = self.handler();
        window.on_load(move || act(&mut |p| p.session.load_preset()));
        let act = self.handler();
        window.on_clear(move || act(&mut |p| p.session.clear_cables()));

        let act = self.handler();
        window.on_help(move || act(&mut |p| p.show_help = true));
        let act = self.handler();
        window.on_close_help(move || act(&mut |p| p.show_help = false));
        let act = self.handler();
        window.on_key(move |text, command, other| act(&mut |p| p.key(&text, command, other)));

        let (act, weak) = (self.handler(), window.as_weak());
        window.on_hide_window(move || {
            if let Some(window) = weak.upgrade().filter(|w| w.get_has_tray()) {
                // Some Linux desktops have no tray, and a minimized window can always be found again.
                if cfg!(target_os = "linux") {
                    window.window().set_minimized(true);
                } else if let Err(error) = window.hide() {
                    eprintln!("Could not hide the window: {error}");
                }
                act(&mut |_| {});
            }
        });
        let (act, weak) = (self.handler(), window.as_weak());
        window.on_show_window(move || {
            if let Some(window) = weak.upgrade() {
                if let Err(error) = window.show() {
                    eprintln!("Could not show the window: {error}");
                }
                window.window().set_minimized(false);
                window.window().with_winit_window(|w| w.focus_window());
                act(&mut |_| {});
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::DemoBackend;

    /// The engine gives apps their own sound back when it is dropped, so nothing may keep it.
    #[test]
    fn closing_the_window_drops_the_engine() {
        i_slint_backend_testing::init_no_event_loop();
        let session = Session::new(DemoBackend::default(), None, HINT);
        let window = SlintWindow::new(session, "Test").unwrap();
        window.window.show().unwrap();
        let patchbay = Rc::downgrade(&window.patchbay);
        drop(window);
        assert!(patchbay.upgrade().is_none());
    }
}
