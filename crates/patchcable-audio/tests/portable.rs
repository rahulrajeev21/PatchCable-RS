use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::thread;

use patchcable_audio::buffers::{deinterleave, interleave};
use patchcable_audio::gate::Gate;
use patchcable_audio::names::{app_name, status};

#[test]
fn helpers_are_named_after_the_outermost_app() {
    let helper = "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Framework.framework/\
                  Helpers/Google Chrome Helper.app/Contents/MacOS/Google Chrome Helper";
    assert_eq!(app_name(helper), "Google Chrome");
    assert_eq!(app_name("/usr/bin/afplay"), "afplay");
    assert_eq!(app_name("/usr/sbin/systemsoundserverd"), "System Sounds");
}

#[test]
fn status_codes_are_readable() {
    assert_eq!(status(0x216f_626a), "'!obj'");
    assert_eq!(status(-50), "-50");
}

#[test]
fn channels_survive_a_round_trip_in_pieces() {
    let left: Vec<f32> = (0..10).map(|i| i as f32).collect();
    let right: Vec<f32> = left.iter().map(|s| -s).collect();
    let mut scratch = [0.0; 8];

    let mut mixed = Vec::new();
    interleave(&left, &right, &mut scratch, |piece| {
        mixed.extend_from_slice(piece)
    });
    assert_eq!(mixed.len(), 20);
    assert_eq!(mixed[..4], [0.0, 0.0, 1.0, -1.0]);

    let (mut l, mut r) = (vec![9.0; 10], vec![9.0; 10]);
    let mut at = 0;
    deinterleave(&mut l, &mut r, &mut scratch, |piece| {
        piece.copy_from_slice(&mixed[at..at + piece.len()]);
        at += piece.len();
    });
    assert_eq!((l, r), (left, right));
}

#[test]
fn nothing_runs_after_a_gate_closes() {
    let runs = Arc::new(AtomicU32::new(0));
    let gate = Arc::new(Gate::new(runs.clone()));
    let audio = gate.clone();
    let thread = thread::spawn(move || {
        while audio.is_open() {
            audio.run(|runs| {
                runs.fetch_add(1, Relaxed);
            });
        }
        audio.run(|runs| {
            runs.fetch_add(1000, Relaxed);
        });
    });
    while runs.load(Relaxed) < 100 {
        thread::yield_now();
    }
    gate.close();
    let count = runs.load(Relaxed);
    thread.join().unwrap();
    assert_eq!(runs.load(Relaxed), count);
}
