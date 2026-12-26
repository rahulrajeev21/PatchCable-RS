use patchcable_core::backend::{AppSessionInfo, AudioFormat, EndpointInfo, EndpointKind};
use patchcable_core::graph::{ConnectError, NodeId, NodeSide, Switchboard};
use patchcable_core::preset;

fn device(id: &str, name: &str, kind: EndpointKind) -> EndpointInfo {
    EndpointInfo {
        id: id.into(),
        name: name.into(),
        kind,
        format: AudioFormat::new(48_000, 2),
        is_default: false,
    }
}

fn app(pid: u32, name: &str) -> AppSessionInfo {
    AppSessionInfo {
        pid,
        name: name.into(),
        endpoint_id: String::new(),
        peak_level: 0.0,
    }
}

fn id(board: &Switchboard, name: &str, side: NodeSide) -> NodeId {
    board.node_by_name(name, side).unwrap().id
}

#[test]
fn cable_validation_and_fanout() {
    let mut board = Switchboard::new();
    let mic = board.upsert_endpoint(&device("mic", "USB Mic", EndpointKind::HardwareInput));
    let spk = board.upsert_endpoint(&device("spk", "Speakers", EndpointKind::HardwareOutput));
    let hp = board.upsert_endpoint(&device("hp", "Headphones", EndpointKind::HardwareOutput));
    let vb = board.upsert_endpoint(&device("vb", "VB-Cable", EndpointKind::VirtualOutput));
    let chrome = board.upsert_app(&app(1001, "chrome.exe"));

    let first = board.connect(mic, hp).unwrap();
    assert_eq!(
        board.connect(mic, hp),
        Err(ConnectError::AlreadyConnected(first))
    );
    for (from, to) in [(mic, mic), (spk, mic), (mic, chrome), (spk, hp)] {
        assert_eq!(board.connect(from, to), Err(ConnectError::WrongDirection));
    }

    board.connect(chrome, vb).unwrap();
    board.connect(chrome, hp).unwrap();
    assert_eq!(board.cables().len(), 3);

    assert!(board.disconnect(first));
    assert!(!board.disconnect(first));
    assert_eq!(board.cables().len(), 2);
    assert_eq!(board.disconnect_node(chrome), 2);
}

#[test]
fn nodes_that_disappear_lose_their_cables() {
    let mut board = Switchboard::new();
    let mic = device("mic", "USB Mic", EndpointKind::HardwareInput);
    let spk = device("spk", "Speakers", EndpointKind::HardwareOutput);
    let hp = device("hp", "Headphones", EndpointKind::HardwareOutput);
    board.update_nodes(&[mic.clone(), spk.clone(), hp.clone()], &[]);
    let mic_id = id(&board, "USB Mic", NodeSide::Source);
    let spk_id = id(&board, "Speakers", NodeSide::Destination);
    let hp_id = id(&board, "Headphones", NodeSide::Destination);
    board.connect(mic_id, spk_id).unwrap();
    let kept = board.connect(mic_id, hp_id).unwrap();

    let version = board.version();
    board.update_nodes(&[mic.clone(), spk, hp.clone()], &[]);
    assert_eq!(board.version(), version, "nothing changed");

    board.update_nodes(&[mic, hp], &[]);
    assert_eq!(
        board.cables().iter().map(|c| c.id).collect::<Vec<_>>(),
        [kept]
    );
    assert!(board.node(spk_id).is_none());
}

#[test]
fn gain_is_limited() {
    let mut board = Switchboard::new();
    let mic = board.upsert_endpoint(&device("mic", "USB Mic", EndpointKind::HardwareInput));
    let hp = board.upsert_endpoint(&device("hp", "Headphones", EndpointKind::HardwareOutput));
    let cable = board.connect(mic, hp).unwrap();
    for (set, expected) in [(5.0, 2.0), (-1.0, 0.0), (1.5, 1.5)] {
        assert!(board.set_gain(cable, set));
        assert_eq!(board.cable(cable).unwrap().gain, expected);
    }
    assert!(!board.set_gain(cable, f32::NAN));
}

fn preset_board(source: &str) -> Switchboard {
    let mut board = Switchboard::new();
    board.update_nodes(
        &[
            device("spk", "Speakers", EndpointKind::HardwareOutput),
            device("hp", "Headphones", EndpointKind::HardwareOutput),
        ],
        &[app(2002, source), app(3003, "chrome.exe")],
    );
    board
}

#[test]
fn preset_round_trip() {
    for source in ["vlc.exe", "odd|name"] {
        let mut board = preset_board(source);
        let text = format!(
            "# PatchCable Preset v1\nCABLE|{source}|Speakers|0.750|0\nCABLE|chrome.exe|Headphones|1.000|1\n"
        );
        assert_eq!(preset::load(&mut board, &text), 2);
        let settings: Vec<_> = board.cables().iter().map(|c| (c.gain, c.muted)).collect();
        assert_eq!(settings, [(0.75, false), (1.0, true)]);
        assert_eq!(preset::save(&board), text);
    }
}

#[test]
fn preset_skips_bad_lines() {
    let mut board = preset_board("vlc.exe");
    let text = "junk\r\nCABLE|\nCABLE|vlc.exe|Speakers\nCABLE|gone.exe|Speakers|1.000|0\n\
                CABLE|vlc.exe|Speakers|NaN|0\r\nCABLE|vlc.exe|Speakers|1.000|0\n";
    assert_eq!(preset::load(&mut board, text), 1);
    assert_eq!(board.cables()[0].gain, 1.0);
}

#[test]
fn a_moved_cable_keeps_its_settings() {
    let mut board = preset_board("vlc.exe");
    let vlc = id(&board, "vlc.exe", NodeSide::Source);
    let chrome = id(&board, "chrome.exe", NodeSide::Source);
    let speakers = id(&board, "Speakers", NodeSide::Destination);
    let headphones = id(&board, "Headphones", NodeSide::Destination);
    let first = board.connect(vlc, speakers).unwrap();
    let other = board.connect(chrome, speakers).unwrap();
    board.set_gain(first, 0.5);
    board.toggle_mute(first);
    let before = board.cable(first).unwrap().clone();

    let moved = board.move_cable(first, headphones).unwrap();
    let mut expected = before.clone();
    (expected.id, expected.dest) = (moved, headphones);
    assert_eq!(board.cables()[0], expected);
    assert_eq!(board.cables()[1].id, other);

    // The source end moves too.
    board.disconnect(other);
    let moved = board.move_cable(moved, chrome).unwrap();
    let cable = board.cable(moved).unwrap();
    assert_eq!((cable.source, cable.dest), (chrome, headphones));
}

#[test]
fn a_cable_that_cannot_move_stays() {
    let mut board = preset_board("vlc.exe");
    let vlc = id(&board, "vlc.exe", NodeSide::Source);
    let speakers = id(&board, "Speakers", NodeSide::Destination);
    let headphones = id(&board, "Headphones", NodeSide::Destination);
    let first = board.connect(vlc, speakers).unwrap();
    let second = board.connect(vlc, headphones).unwrap();
    let (before, version) = (board.cables().to_vec(), board.version());

    assert_eq!(
        board.move_cable(first, headphones),
        Err(ConnectError::AlreadyConnected(second))
    );
    assert_eq!(board.move_cable(first, speakers), Ok(first));
    assert_eq!(board.cables(), before);
    assert_eq!(board.version(), version, "nothing changed");

    board.disconnect(first);
    assert_eq!(
        board.move_cable(first, speakers),
        Err(ConnectError::UnknownCable)
    );
}
