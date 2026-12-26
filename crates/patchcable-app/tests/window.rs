//! Presets, the help screen and keyboard shortcuts.

use std::fs;
use std::path::{Path, PathBuf};

use iced::keyboard::key::{Code, Named, Physical};
use iced::keyboard::{Event, Key, Location, Modifiers};

use patchcable_app::app::{App, Message};
use patchcable_app::demo::DemoBackend;
use patchcable_app::shortcuts;
use patchcable_core::graph::NodeSide;

/// A preset file in a folder that does not exist yet.
fn preset_file(test: &str) -> PathBuf {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(test);
    let _ = fs::remove_dir_all(&folder);
    folder.join("test.preset")
}

fn start(file: &Path) -> App<DemoBackend> {
    App::new(DemoBackend::default(), Some(file.to_path_buf()))
}

fn plug_mic_into_speakers(app: &mut App<DemoBackend>) {
    let node = |name, side| app.session.board().node_by_name(name, side).unwrap().id;
    let source = node("Microphone (USB Audio)", NodeSide::Source);
    let dest = node("Speakers (HD Audio)", NodeSide::Destination);
    let _ = app.update(Message::Connect { source, dest });
}

fn click(app: &mut App<DemoBackend>, label: &str) {
    let mut simulator = iced_test::simulator(app.view());
    simulator.click(label).unwrap();
    let messages: Vec<_> = simulator.into_messages().collect();
    assert!(!messages.is_empty(), "{label} does nothing");
    for message in messages {
        let _ = app.update(message);
    }
}

fn shows(app: &App<DemoBackend>, words: &str) -> bool {
    iced_test::simulator(app.view()).find(words).is_ok()
}

#[test]
fn saved_cables_come_back() {
    let file = preset_file("saved_cables_come_back");
    let mut app = start(&file);
    plug_mic_into_speakers(&mut app);
    click(&mut app, "Save");
    assert!(shows(&app, "Saved 1 cable(s)"));

    click(&mut app, "Clear cables");
    assert!(app.session.board().cables().is_empty());
    click(&mut app, "Load");
    assert_eq!(app.session.board().cables().len(), 1);

    assert_eq!(start(&file).session.board().cables().len(), 1);
}

#[test]
fn loading_nothing_keeps_the_cables() {
    let mut app = start(&preset_file("loading_nothing_keeps_the_cables"));
    plug_mic_into_speakers(&mut app);
    click(&mut app, "Load");
    assert!(shows(&app, "No saved cables yet"));
    assert_eq!(app.session.board().cables().len(), 1);
}

#[test]
fn loading_says_when_a_device_is_missing() {
    let file = preset_file("loading_says_when_a_device_is_missing");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, "CABLE|Gone|Speakers (HD Audio)|1.000|0\n").unwrap();
    let app = start(&file);
    let status = "Loaded 0 of 1 cables. The others need a device or app that is not here.";
    assert!(shows(&app, status));
}

#[test]
fn help_opens_and_closes() {
    let mut app = App::new(DemoBackend::default(), None);
    assert!(!shows(&app, "Controls"));
    click(&mut app, "Help");
    assert!(shows(&app, "Controls"));
    click(&mut app, "Close");
    assert!(!shows(&app, "Controls"));
}

#[test]
fn help_covers_the_window() {
    let mut app = App::new(DemoBackend::default(), None);
    let _ = app.update(Message::ToggleHelp);
    // The click lands beside the help, which closes it, and must not reach the button underneath.
    let mut simulator = iced_test::simulator(app.view());
    simulator.click("Clear cables").unwrap();
    let messages: Vec<_> = simulator.into_messages().collect();
    assert_eq!(messages, [Message::CloseHelp]);

    let mut simulator = iced_test::simulator(app.view());
    simulator.click("Controls").unwrap();
    assert_eq!(simulator.into_messages().count(), 0);
}

fn press(key: Key, code: Code, modifiers: Modifiers) -> Option<Message> {
    shortcuts::message(Event::KeyPressed {
        modified_key: key.clone(),
        key,
        physical_key: Physical::Code(code),
        location: Location::Standard,
        modifiers,
        text: None,
        repeat: false,
    })
}

#[test]
fn keyboard_shortcuts() {
    let letter = |text: &str, code, modifiers| press(Key::Character(text.into()), code, modifiers);
    let (none, command) = (Modifiers::empty(), Modifiers::COMMAND);
    assert_eq!(letter("s", Code::KeyS, command), Some(Message::SavePreset));
    assert_eq!(letter("l", Code::KeyL, command), Some(Message::LoadPreset));
    assert_eq!(letter("h", Code::KeyH, none), Some(Message::ToggleHelp));
    assert_eq!(letter("r", Code::KeyR, none), Some(Message::Refresh));
    // Cmd+H hides an app on macOS.
    assert_eq!(letter("h", Code::KeyH, command), None);
    assert_eq!(letter("s", Code::KeyS, none), None);
    // The S key on a Russian keyboard.
    assert_eq!(letter("ы", Code::KeyS, command), Some(Message::SavePreset));

    let named = |key, code| press(Key::Named(key), code, none);
    assert_eq!(named(Named::F1, Code::F1), Some(Message::ToggleHelp));
    assert_eq!(named(Named::F5, Code::F5), Some(Message::Refresh));
    assert_eq!(named(Named::Escape, Code::Escape), Some(Message::CloseHelp));
}
