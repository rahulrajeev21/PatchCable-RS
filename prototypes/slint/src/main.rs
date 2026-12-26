//! Prototype only: the PatchCable engine, unchanged, behind a Slint window.
mod demo;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use patchcable_core::engine::Engine;
use patchcable_core::graph::*;
use slint::platform::{PointerEventButton, WindowEvent};
use slint::{Color, ComponentHandle, LogicalPosition, Model, ModelRc, Timer, TimerMode, VecModel};

slint::include_modules!();

const COLORS: [u32; 6] = [0x22b8d3, 0xf5a020, 0x2fc486, 0xe85fa8, 0x9b7bf5, 0xf25c70];
const W: f32 = 380.0;
const H: f32 = 84.0;

type P = (f32, f32);
struct State {
    board: Switchboard,
    engine: Engine<demo::DemoBackend>,
    from: Option<NodeId>,
    mouse: P,
    width: f32,
    status: String,
}

fn rgb(c: u32) -> Color {
    Color::from_argb_encoded(0xff00_0000 | c)
}
fn curve(a: P, b: P) -> [P; 4] {
    let dx = (b.0 - a.0).abs();
    let (reach, sag) = ((dx * 0.35).max(50.0), 60.0 + dx * 0.18);
    [a, (a.0 + reach, a.1 + sag), (b.0 - reach, b.1 + sag), b]
}
fn point(c: &[P; 4], t: f32) -> P {
    let u = 1.0 - t;
    let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
    (0..4).fold((0.0, 0.0), |p, i| (p.0 + w[i] * c[i].0, p.1 + w[i] * c[i].1))
}

impl State {
    fn cards(&self) -> Vec<(NodeId, NodeSide, P, P)> {
        let mut rows = [0, 0];
        self.board
            .nodes()
            .iter()
            .map(|n| {
                let source = n.side() == NodeSide::Source;
                let row = &mut rows[usize::from(source)];
                let y = 72.0 + *row as f32 * (H + 14.0);
                *row += 1;
                let x = if source { 24.0 } else { self.width - 24.0 - W };
                let jx = if source { x + W - 38.0 } else { x + 38.0 };
                (n.id, n.side(), (x, y), (jx, y + H / 2.0))
            })
            .collect()
    }
    fn card_at(&self, p: P) -> Option<(NodeId, NodeSide)> {
        let hit = |c: P| (c.0..c.0 + W).contains(&p.0) && (c.1..c.1 + H).contains(&p.1);
        self.cards().iter().find(|c| hit(c.2)).map(|c| (c.0, c.1))
    }
    fn curve(&self, c: &Cable) -> Option<[P; 4]> {
        let cards = self.cards();
        let jack = |id| cards.iter().find(|x| x.0 == id).map(|x| x.3);
        Some(curve(jack(c.source)?, jack(c.dest)?))
    }
    fn cable_at(&self, p: P) -> Option<CableId> {
        self.board.cables().iter().find(|c| {
            self.curve(c).is_some_and(|k| {
                (0..=80).any(|i| {
                    let q = point(&k, i as f32 / 80.0);
                    (q.0 - p.0).hypot(q.1 - p.1) < 10.0
                })
            })
        }).map(|c| c.id)
    }
    fn show(&self, app: &App) {
        let cards = self.cards();
        let from_side = self.from.and_then(|id| self.board.node(id)).map(|n| n.side());
        let over = self.card_at(self.mouse);
        let nodes: Vec<NodeView> = cards.iter().filter_map(|(id, side, at, jack)| {
            let n = self.board.node(*id)?;
            let (badge, tint) = match n.kind {
                NodeKind::AppOutput => ("APP", 0x22d3ee),
                NodeKind::HardwareInput => ("MIC", 0xf59e0b),
                NodeKind::VirtualInput => ("V-IN", 0xa78bfa),
                NodeKind::HardwareOutput => ("OUT", 0x34d399),
                NodeKind::VirtualOutput => ("V-BUS", 0xf472b6),
            };
            Some(NodeView {
                name: n.name.as_str().into(),
                detail: if n.kind == NodeKind::AppOutput { "App".into() } else { "48000 Hz, stereo".into() },
                badge: badge.into(), tint: rgb(tint),
                x: at.0, y: at.1, w: W, h: H, jack_x: jack.0, jack_y: jack.1,
                source: *side == NodeSide::Source,
                target: from_side.is_some_and(|s| s != *side) && over.is_some_and(|o| o.0 == *id),
            })
        }).collect();
        let view = |k: [P; 4], tint: u32| CableView {
            x1: k[0].0, y1: k[0].1, ax: k[1].0, ay: k[1].1, bx: k[2].0, by: k[2].1, x2: k[3].0, y2: k[3].1,
            tint: rgb(tint), gain: 1.0, ..Default::default()
        };
        let name = |id| self.board.node(id).map_or("", |n| n.name.as_str());
        let hovered = if self.from.is_none() { self.cable_at(self.mouse) } else { None };
        let cables: Vec<CableView> = self.board.cables().iter().enumerate().filter_map(|(i, c)| {
            Some(CableView {
                muted: c.muted, gain: c.gain,
                title: name(c.source).into(), subtitle: format!("to {}", name(c.dest)).into(),
                hovered: hovered == Some(c.id),
                ..view(self.curve(c)?, COLORS[i % 6])
            })
        }).collect();
        // Only the meters move while nothing is touched, so rows change only when their contents do.
        update(app.get_nodes(), nodes, |rows| app.set_nodes(rows));
        update(app.get_cables(), cables, |rows| app.set_cables(rows));
        // Whole meter segments, so that a change too small to see does not redraw the window.
        let lit = |level: f32, segments: f32| (level.clamp(0.0, 1.0) * segments).ceil() / segments;
        let peak = |id| self.board.node(id).map_or(0.0, |n| n.peak_level);
        let levels = cards.iter().map(|c| lit(peak(c.0), 22.0)).collect();
        update(app.get_node_levels(), levels, |rows| app.set_node_levels(rows));
        let level = |c: &Cable| if c.muted { 0.0 } else { peak(c.source) * c.gain };
        let levels = self.board.cables().iter().map(|c| lit(level(c), 14.0)).collect();
        update(app.get_cable_levels(), levels, |rows| app.set_cable_levels(rows));
        app.set_dragging(self.from.is_some());
        if let Some(card) = self.from.and_then(|f| cards.iter().find(|c| c.0 == f)) {
            let k = if card.1 == NodeSide::Source { curve(card.3, self.mouse) } else { curve(self.mouse, card.3) };
            app.set_loose(view(k, 0x38bdf8));
        }
        app.set_status(self.status.as_str().into());
    }
}

/// Changes only the rows that differ. A new model would rebuild everything drawn from it.
fn update<T: Clone + PartialEq + 'static>(old: ModelRc<T>, new: Vec<T>, replace: impl Fn(ModelRc<T>)) {
    if old.row_count() != new.len() {
        return replace(ModelRc::new(VecModel::from(new)));
    }
    for (i, row) in new.into_iter().enumerate() {
        if old.row_data(i).as_ref() != Some(&row) {
            old.set_row_data(i, row);
        }
    }
}

fn save(app: &App, path: &str) {
    let s = app.window().take_snapshot().unwrap();
    let file = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
    let mut e = png::Encoder::new(file, s.width(), s.height());
    e.set_color(png::ColorType::Rgba);
    e.write_header().unwrap().write_image_data(s.as_bytes()).unwrap();
}

fn main() -> Result<(), slint::PlatformError> {
    let app = App::new()?;
    let state = Rc::new(RefCell::new(State {
        board: Switchboard::new(), engine: Engine::new(Default::default()),
        from: None, mouse: (-1.0, -1.0), width: 1180.0,
        status: "Drag between jacks to plug in. Turn a knob for gain. Right-click a cable to unplug.".into(),
    }));
    // Every action changes the state, syncs the engine, then shows the result: the same loop as `App::update` today.
    let act = {
        let (state, app) = (state.clone(), app.as_weak());
        Rc::new(move |f: &dyn Fn(&mut State)| {
            let (mut s, Some(app)) = (state.borrow_mut(), app.upgrade()) else { return };
            f(&mut s);
            let State { board, engine, .. } = &mut *s;
            engine.sync(board);
            s.show(&app);
        })
    };
    let a = act.clone();
    app.on_pressed(move |x, y, right| a(&|s| {
        let (card, cable) = (s.card_at((x, y)), s.cable_at((x, y)));
        s.mouse = (x, y);
        match (card, cable, right) {
            (Some(c), _, false) => s.from = Some(c.0),
            (Some(c), _, true) => { s.board.disconnect_node(c.0); }
            (None, Some(c), false) => { s.board.toggle_mute(c); }
            (None, Some(c), true) => { s.board.disconnect(c); }
            _ => {}
        }
    }));
    let a = act.clone();
    app.on_moved(move |x, y| a(&|s| s.mouse = (x, y)));
    let a = act.clone();
    app.on_released(move |x, y| a(&|s| {
        let Some(from) = s.from.take() else { return };
        let Some((to, side)) = s.card_at((x, y)) else { return };
        let (src, dst) = if side == NodeSide::Destination { (from, to) } else { (to, from) };
        let _ = s.board.connect(src, dst);
    }));
    let a = act.clone();
    app.on_scrolled(move |x, y, d| a(&|s| {
        if let Some(c) = s.cable_at((x, y)) {
            let gain = s.board.cable(c).map_or(1.0, |c| c.gain);
            s.board.set_gain(c, gain + d / 600.0);
        }
    }));
    let edit = |f: fn(&mut Switchboard, CableId, f32)| {
        let a = act.clone();
        move |i: i32, d: f32| a(&|s| if let Some(c) = s.board.cables().get(i as usize).map(|c| c.id) { f(&mut s.board, c, d) })
    };
    app.on_turn(edit(|b, c, d| { let g = b.cable(c).map_or(1.0, |c| c.gain); b.set_gain(c, (g + d).clamp(0.0, 2.0)); }));
    let r = edit(|b, c, _| { b.set_gain(c, 1.0); });
    app.on_reset(move |i| r(i, 0.0));
    let m = edit(|b, c, _| { b.toggle_mute(c); });
    app.on_mute(move |i| m(i, 0.0));

    act(&|s| { let _ = s.engine.refresh(&mut s.board); });
    let tick = Timer::default();
    let a = act.clone();
    tick.start(TimerMode::Repeated, Duration::from_millis(33), move || a(&|_| {}));
    // The Iced app also looks for devices once a second.
    let refresh = Timer::default();
    let a = act.clone();
    refresh.start(TimerMode::Repeated, Duration::from_secs(1), move || a(&|s| { let _ = s.engine.refresh(&mut s.board); }));

    // `--shots FOLDER` drives the window with mouse events, checks the result, and saves pictures.
    let args: Vec<_> = std::env::args().collect();
    // `--patched` starts with three cables, to measure processor use.
    if args.iter().any(|a| a == "--patched") {
        act(&|s| {
            for (from, to) in [
                ("Browser", "Speakers (HD Audio)"),
                ("Music player", "Kopfhörer (Écouteurs USB)"),
                ("Microphone (USB Audio)", "CABLE Input (Virtual Cable)"),
            ] {
                let id = |name, side| s.board.node_by_name(name, side).map(|n| n.id);
                if let (Some(from), Some(to)) = (id(from, NodeSide::Source), id(to, NodeSide::Destination)) {
                    let _ = s.board.connect(from, to);
                }
            }
        });
    }
    let script = Timer::default();
    if let Some(dir) = args.iter().position(|a| a == "--shots").and_then(|i| args.get(i + 1)).cloned() {
        let (state, weak) = (state.clone(), app.as_weak());
        let mut step = 0;
        script.start(TimerMode::Repeated, Duration::from_millis(300), move || {
            let app = weak.unwrap();
            let jack = |name: &str, side| { let s = state.borrow(); let id = s.board.node_by_name(name, side).unwrap().id; s.cards().iter().find(|c| c.0 == id).unwrap().3 };
            let at = |p: P| LogicalPosition::new(p.0, p.1);
            let send = |e| app.window().dispatch_event(e);
            let b = PointerEventButton::Left;
            let drag = |from: P, to: P, drop: bool| {
                send(WindowEvent::PointerMoved { position: at(from) });
                send(WindowEvent::PointerPressed { position: at(from), button: b });
                send(WindowEvent::PointerMoved { position: at(to) });
                if drop { send(WindowEvent::PointerReleased { position: at(to), button: b }); }
            };
            use NodeSide::*;
            let plug = |a: &str, z: &str| drag(jack(a, Source), jack(z, Destination), true);
            match step {
                0 => plug("Browser", "Speakers (HD Audio)"),
                1 => plug("Music player", "Kopfhörer (Écouteurs USB)"),
                2 => plug("Microphone (USB Audio)", "CABLE Input (Virtual Cable)"),
                3 => { assert_eq!(state.borrow().board.cables().len(), 3); drag((84.0, 660.0), (84.0, 610.0), true); }
                4 => { let g = state.borrow().board.cables()[0].gain; println!("knob drag: gain {g}"); assert!(g > 1.5); drag((316.0, 660.0), (316.0, 690.0), true); }
                5 => { drag((649.0, 670.0), (649.0, 670.0), true); }
                6 => { assert!(state.borrow().board.cables()[2].muted); send(WindowEvent::PointerMoved { position: at((590.0, 740.0)) }); }
                8 => save(&app, &format!("{dir}/patched.png")),
                9 => drag(jack("CABLE Output (Virtual Cable)", Source), (jack("Speakers (HD Audio)", Destination).0 + 6.0, jack("Speakers (HD Audio)", Destination).1 + 14.0), false),
                10 => { save(&app, &format!("{dir}/dragging.png")); send(WindowEvent::PointerReleased { position: at((590.0, 420.0)), button: b }); }
                11 => {
                    let mid = { let s = state.borrow(); point(&s.curve(&s.board.cables()[0]).unwrap(), 0.35) };
                    send(WindowEvent::PointerMoved { position: at(mid) });
                    send(WindowEvent::PointerPressed { position: at(mid), button: PointerEventButton::Right });
                    send(WindowEvent::PointerReleased { position: at(mid), button: PointerEventButton::Right });
                }
                12 => { println!("cables left: {}", state.borrow().board.cables().len()); assert_eq!(state.borrow().board.cables().len(), 2); println!("all steps passed"); slint::quit_event_loop().unwrap(); }
                _ => {}
            }
            step += 1;
        });
    }
    app.run()
}
