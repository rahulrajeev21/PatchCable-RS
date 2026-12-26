//! What the app does, tested without a window.

use std::fs;
use std::path::PathBuf;

use patchcable_app::demo::DemoBackend;
use patchcable_app::session::Session;
use patchcable_core::graph::{CableId, NodeId, NodeSide};

fn session(preset_file: Option<PathBuf>) -> Session<DemoBackend> {
    Session::new(DemoBackend::default(), preset_file)
}

fn node(session: &Session<DemoBackend>, name: &str, side: NodeSide) -> NodeId {
    session.board().node_by_name(name, side).unwrap().id
}

fn plug_mic_into_speakers(session: &mut Session<DemoBackend>) -> CableId {
    let mic = node(session, "Microphone (USB Audio)", NodeSide::Source);
    let speakers = node(session, "Speakers (HD Audio)", NodeSide::Destination);
    session.connect(mic, speakers);
    session.board().cables()[0].id
}

#[test]
fn each_action_says_what_it_did() {
    let mut session = session(None);
    assert!(session.status().starts_with("Drag between jacks"));

    let cable = plug_mic_into_speakers(&mut session);
    let patched = "Patched Microphone (USB Audio) to Speakers (HD Audio)";
    assert_eq!(session.status(), patched);
    assert_eq!(session.counts(), "1 cables, 7 devices and apps");

    session.toggle_mute(cable);
    assert_eq!(session.status(), "Cable muted");
    session.toggle_mute(cable);
    assert_eq!(session.status(), "Cable unmuted");
    session.change_gain(cable, -0.25);
    assert_eq!(session.status(), "Cable gain: 75%");
    session.unplug(cable);
    assert_eq!(session.status(), "Cable unplugged");

    plug_mic_into_speakers(&mut session);
    let speakers = node(&session, "Speakers (HD Audio)", NodeSide::Destination);
    session.unplug_node(speakers);
    assert_eq!(session.status(), "Unplugged 1 cable(s)");
    session.clear_cables();
    assert_eq!(session.status(), "Cleared all cables");
    session.refresh();
    assert_eq!(session.status(), "Looked for devices and apps");
}

#[test]
fn gain_moves_in_whole_percentages() {
    let mut session = session(None);
    let cable = plug_mic_into_speakers(&mut session);
    for change in [-0.1, -0.1, -0.1, 0.1, 0.1, 0.1] {
        session.change_gain(cable, change);
    }
    assert_eq!(session.board().cables()[0].gain, 1.0);
}

#[test]
fn saving_needs_a_folder() {
    let mut session = session(None);
    session.save_preset();
    let status = "Could not save: no folder for your data was found";
    assert_eq!(session.status(), status);
}

#[test]
fn a_new_session_starts_with_the_saved_cables() {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("session_presets");
    let _ = fs::remove_dir_all(&folder);
    let file = folder.join("test.preset");

    let mut first = session(Some(file.clone()));
    let cable = plug_mic_into_speakers(&mut first);
    first.change_gain(cable, 0.5);
    first.save_preset();
    assert_eq!(first.status(), "Saved 1 cable(s)");

    let second = session(Some(file));
    assert_eq!(second.board().cables()[0].gain, 1.5);
}

#[test]
fn moving_a_cable_says_where_it_went() {
    let mut session = session(None);
    let cable = plug_mic_into_speakers(&mut session);
    let headphones = node(&session, "Kopfhörer (Écouteurs USB)", NodeSide::Destination);
    session.move_cable(cable, headphones);
    assert_eq!(
        session.status(),
        "Moved a cable to Kopfhörer (Écouteurs USB)"
    );
    assert_eq!(session.board().cables()[0].dest, headphones);

    let mic = node(&session, "Microphone (USB Audio)", NodeSide::Source);
    let speakers = node(&session, "Speakers (HD Audio)", NodeSide::Destination);
    session.connect(mic, speakers);
    let second = session.board().cables()[1].id;
    session.move_cable(second, headphones);
    assert_eq!(
        session.status(),
        "There is already a cable to Kopfhörer (Écouteurs USB)"
    );
    assert_eq!(session.board().cables().len(), 2);
}
