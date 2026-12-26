//! What the app does, tested without a window.

use std::fs;
use std::path::PathBuf;

use patchcable_app::demo::DemoBackend;
use patchcable_app::session::Session;
use patchcable_core::graph::{CableId, NodeId, NodeSide};

fn session(preset_file: Option<PathBuf>) -> Session<DemoBackend> {
    Session::new(DemoBackend::default(), preset_file, "Hint")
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

/// A preset file in a folder that does not exist yet.
fn preset_file(test: &str) -> PathBuf {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(test);
    let _ = fs::remove_dir_all(&folder);
    folder.join("test.preset")
}

#[test]
fn each_action_says_what_it_did() {
    let mut session = session(None);
    assert_eq!(session.status(), "Hint");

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
    let file = preset_file("a_new_session_starts_with_the_saved_cables");

    let mut first = session(Some(file.clone()));
    let cable = plug_mic_into_speakers(&mut first);
    first.change_gain(cable, 0.5);
    first.save_preset();
    assert_eq!(first.status(), "Saved 1 cable(s)");

    let second = session(Some(file));
    assert_eq!(second.board().cables()[0].gain, 1.5);
}

#[test]
fn loading_brings_back_cleared_cables() {
    let file = preset_file("loading_brings_back_cleared_cables");
    let mut session = session(Some(file));
    plug_mic_into_speakers(&mut session);
    session.save_preset();
    session.clear_cables();
    session.load_preset();
    assert_eq!(session.board().cables().len(), 1);
}

#[test]
fn loading_nothing_keeps_the_cables() {
    let file = preset_file("loading_nothing_keeps_the_cables");
    let mut session = session(Some(file));
    plug_mic_into_speakers(&mut session);
    session.load_preset();
    assert_eq!(session.status(), "No saved cables yet");
    assert_eq!(session.board().cables().len(), 1);
}

#[test]
fn loading_says_when_a_device_is_missing() {
    let file = preset_file("loading_says_when_a_device_is_missing");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, "CABLE|Gone|Speakers (HD Audio)|1.000|0\n").unwrap();
    let session = session(Some(file));
    let status = "Loaded 0 of 1 cables. The others need a device or app that is not here.";
    assert_eq!(session.status(), status);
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
