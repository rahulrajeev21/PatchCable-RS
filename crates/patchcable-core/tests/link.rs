use std::f64::consts::TAU;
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
    let count: Vec<f32> = (0..20_480).map(|i| i as f32).collect();
    let mut out = [0.0; 512];
    let (start, rest) = count.split_at(1024);
    for block in start.chunks(512) {
        writer.push(block, mono);
    }
    reader.mix_into(&mut out, mono);
    for block in rest.chunks(512) {
        writer.push(block, mono);
    }
    reader.mix_into(&mut out, mono);
    let delay = 20_480.0 - out[511];
    assert!((0.0..700.0).contains(&delay), "{delay} frames behind");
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
fn two_threads_keep_frames_in_order_without_gaps() {
    const TOTAL: u32 = 200_000;
    // At this rate the delay limit is above the capacity, so audio is only dropped before it starts to play.
    let format = AudioFormat::new(768_000, 2);
    let (_, mut writer, mut reader) = link(1.0, false);

    let producer = thread::spawn(move || {
        let mut sent = 0;
        while sent < TOTAL {
            // The left side counts frames. The right side is 1, which shows the gain while audio fades.
            let block: Vec<f32> = (sent..TOTAL.min(sent + 128))
                .flat_map(|i| [(i + 1) as f32, 1.0])
                .collect();
            let pushed = writer.push(&block, format);
            sent += pushed as u32;
            if pushed == 0 {
                thread::yield_now();
            }
        }
    });

    let (mut last, mut was_silent) = (0.0, true);
    loop {
        let finished = producer.is_finished();
        let mut out = [0.0; 200];
        reader.mix_into(&mut out, format);
        if out == [0.0; 200] {
            if finished {
                break;
            }
            thread::yield_now();
        }
        for frame in out.chunks(2) {
            if frame[1] == 0.0 {
                was_silent = true;
                continue;
            }
            // Close to 1 because of speed changes. While nothing is heard, it may skip ahead.
            let step = frame[0] / frame[1] - last;
            let most = if was_silent { f32::MAX } else { 1.1 };
            assert!((0.9..most).contains(&step), "{step} after {last}");
            last += step;
            was_silent = false;
        }
    }
    producer.join().unwrap();
    assert!(last > (TOTAL - 1000) as f32, "stopped at {last}");
}

/// An app may hand over a lot at once when it starts. Playing all of it would keep the delay long.
#[test]
fn a_burst_at_the_start_does_not_add_delay() {
    let format = AudioFormat::new(48_000, 1);
    let (_, mut writer, mut reader) = link(1.0, false);
    let mut sent = 0;
    let mut push = |frames: usize| {
        let block: Vec<f32> = (sent..sent + frames).map(|i| i as f32).collect();
        writer.push(&block, format);
        sent += frames;
        sent as f32
    };
    push(3000);
    let newest = push(512);
    let mut out = [0.0; 512];
    reader.mix_into(&mut out, format);
    let delay = newest - out[511];
    assert!((0.0..700.0).contains(&delay), "{delay} frames behind");
}

/// The delay limit must leave room for the largest blocks that a system may use.
#[test]
fn large_blocks_do_not_click() {
    let jump = largest_jump(2048, 48_000, 48_000, 0.0);
    assert!(jump < 1.1, "{jump}");
}

/// Plays a tone for a minute between two devices whose clocks and wake-up times differ a little.
fn largest_jump(block_size: usize, source: u32, dest: u32, drift: f64) -> f32 {
    let tone = |frame: usize| (frame as f64 * 440.0 / f64::from(source) * TAU).sin() as f32;
    let (_, mut writer, mut reader) = link(1.0, false);
    let source_time = block_size as f64 / f64::from(source);
    let dest_time = block_size as f64 / f64::from(dest) * (1.0 + drift);
    // Up to a millisecond late, in a fixed pattern.
    let late = |i: usize| (i * 7919 % 1000) as f64 * 1e-6;

    let (mut written, mut read) = (0, 0);
    let (mut last, mut largest) = (0.0f32, 0.0f32);
    while read as f64 * dest_time < 60.0 {
        if written as f64 * source_time + late(written)
            <= read as f64 * dest_time + late(read + 500)
        {
            let start = written * block_size;
            let block: Vec<f32> = (start..start + block_size).map(tone).collect();
            writer.push(&block, AudioFormat::new(source, 1));
            written += 1;
        } else {
            let mut out = vec![0.0; block_size];
            reader.mix_into(&mut out, AudioFormat::new(dest, 1));
            read += 1;
            for sample in out {
                // Starting up may be uneven.
                if read as f64 * dest_time > 1.0 {
                    largest = largest.max((sample - last).abs());
                }
                last = sample;
            }
        }
    }
    largest * dest as f32 / (440.0 * TAU as f32)
}

/// A jump of 1 is the steepest part of the tone. A click is much larger.
#[test]
fn clocks_that_drift_apart_do_not_click() {
    for (source, dest) in [(48_000, 48_000), (48_000, 44_100), (44_100, 48_000)] {
        for drift in [-1e-4, 0.0, 1e-4] {
            let jump = largest_jump(512, source, dest, drift);
            assert!(jump < 1.1, "{source} to {dest}, drift {drift}: {jump}");
        }
    }
}
