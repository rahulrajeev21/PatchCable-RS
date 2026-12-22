use std::thread;

use patchcable_core::backend::AudioFormat;
use patchcable_core::link::{LINK_CAPACITY, link};

const STEREO: AudioFormat = AudioFormat::new(48_000, 2);

#[test]
fn drops_what_does_not_fit() {
    let (_, mut writer, _reader) = link(1.0, false);
    let block = vec![0.0; LINK_CAPACITY * 2 - 200];
    assert_eq!(writer.push(&block, STEREO), LINK_CAPACITY - 100);
    assert_eq!(writer.push(&block, STEREO), 100);
    assert_eq!(writer.push(&block, STEREO), 0);
}

#[test]
fn drops_old_audio_when_far_behind() {
    let (_, mut writer, mut reader) = link(1.0, false);
    let mono = AudioFormat::new(48_000, 1);
    let count: Vec<f32> = (0..LINK_CAPACITY).map(|i| i as f32).collect();
    writer.push(&count, mono);
    let mut out = [0.0; 4];
    reader.mix_into(&mut out, mono);
    let start = (LINK_CAPACITY - 4000) as f32;
    assert_eq!(out, [start, start + 1.0, start + 2.0, start + 3.0]);
}

#[test]
fn gain_changes_are_smooth_and_mute_is_silent() {
    let (control, mut writer, mut reader) = link(1.0, false);
    let mut next = || {
        writer.push(&[1.0; 960], STEREO);
        let mut out = [0.0; 960];
        reader.mix_into(&mut out, STEREO);
        out
    };
    assert_eq!(next(), [1.0; 960]);
    control.set(1.0, true);
    let fade = next();
    assert!(fade.windows(3).all(|w| (w[0] - w[2]).abs() < 0.01));
    assert!(fade[958] < 0.01);
    assert_eq!(next(), [0.0; 960]);
}

#[test]
fn two_threads_keep_every_frame_in_order() {
    const TOTAL: u32 = 200_000;
    // At this rate the delay limit is above the capacity, so nothing is dropped on purpose.
    let format = AudioFormat::new(192_000, 1);
    let (_, mut writer, mut reader) = link(1.0, false);

    let producer = thread::spawn(move || {
        let mut sent = 0;
        while sent < TOTAL {
            let block: Vec<f32> = (sent..TOTAL.min(sent + 128))
                .map(|i| (i + 1) as f32)
                .collect();
            let pushed = writer.push(&block, format);
            sent += pushed as u32;
            if pushed == 0 {
                thread::yield_now();
            }
        }
    });

    let mut expected = 1.0;
    while expected <= TOTAL as f32 {
        let mut out = [0.0; 100];
        reader.mix_into(&mut out, format);
        // Zeros mean that nothing had arrived yet.
        for sample in out.into_iter().take_while(|s| *s != 0.0) {
            assert_eq!(sample, expected);
            expected += 1.0;
        }
        if out[0] == 0.0 {
            thread::yield_now();
        }
    }
    producer.join().unwrap();
}
