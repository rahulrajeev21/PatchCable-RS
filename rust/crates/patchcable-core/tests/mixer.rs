use std::f64::consts::TAU;

use patchcable_core::backend::AudioFormat;
use patchcable_core::link::link;
use patchcable_core::mixer::{Resampler, clamp, peak, stereo_frames};

const UNITY: (f32, f32) = (1.0, 1.0);

fn sine(rate: f64, frames: usize) -> Vec<f32> {
    (0..frames)
        .map(|i| (0.8 * (TAU * 440.0 * i as f64 / rate).sin()) as f32)
        .collect()
}

#[test]
fn mono_to_stereo_with_gain() {
    let mut out = [0.0; 8];
    let format = AudioFormat::new(48_000, 2);
    let src = stereo_frames(&[0.5, -0.5, 0.25, -0.25], 1);
    let written = Resampler::default().mix_into(src, 48_000, &mut out, format, (0.5, 0.5));
    assert_eq!(written, 4);
    assert_eq!(
        out,
        [0.25, 0.25, -0.25, -0.25, 0.125, 0.125, -0.125, -0.125]
    );
}

#[test]
fn other_channel_counts() {
    let surround = [0.1, 0.2, 0.9, 0.9, 0.3, 0.4, 0.9, 0.9];
    let mut mono = [0.0; 2];
    let format = AudioFormat::new(48_000, 1);
    Resampler::default().mix_into(
        stereo_frames(&surround, 4),
        48_000,
        &mut mono,
        format,
        UNITY,
    );
    assert!((mono[0] - 0.15).abs() < 1e-6 && (mono[1] - 0.35).abs() < 1e-6);

    let mut quad = [0.0; 4];
    let format = AudioFormat::new(48_000, 4);
    Resampler::default().mix_into(
        stereo_frames(&[0.5, 0.6], 2),
        48_000,
        &mut quad,
        format,
        UNITY,
    );
    assert_eq!(quad, [0.5, 0.6, 0.0, 0.0]);
}

#[test]
fn resamples_44100_to_48000() {
    let src = sine(44_100.0, 441);
    let mut out = [0.0; 960];
    let format = AudioFormat::new(48_000, 2);
    let mut rs = Resampler::default();
    let written = rs.mix_into(stereo_frames(&src, 1), 44_100, &mut out, format, UNITY);
    assert!(written >= 475);
    assert!((0.75..=0.81).contains(&peak(&out)));
    let used = &out[..written * 2];
    let rms = (used.iter().map(|s| s * s).sum::<f32>() / used.len() as f32).sqrt();
    assert!((0.50..0.62).contains(&rms));
}

#[test]
fn clamps() {
    let mut buf = [0.8, 1.5, -1.7, -0.4];
    clamp(&mut buf);
    assert_eq!(buf, [0.8, 1.0, -1.0, -0.4]);
}

/// The Odin engine loses one or two frames per block here, which is heard as clicks.
#[test]
fn different_rates_join_up_between_blocks() {
    for (src_rate, out_rate) in [(44_100u32, 48_000u32), (48_000, 44_100), (96_000, 48_000)] {
        let (in_block, out_block) = (src_rate as usize / 100, out_rate as usize / 100);
        let blocks = 500;
        let tone = sine(src_rate.into(), in_block * (blocks + 1));
        let (_, mut writer, mut reader) = link(1.0, false);

        let mut input = tone.chunks(in_block);
        let mono_in = AudioFormat::new(src_rate, 1);
        let mono_out = AudioFormat::new(out_rate, 1);
        // One block ahead, as a real output would be.
        writer.push(input.next().unwrap(), mono_in);
        let mut heard = Vec::new();
        for block in input {
            assert_eq!(writer.push(block, mono_in), in_block);
            let mut out = vec![0.0; out_block];
            reader.mix_into(&mut out, mono_out);
            heard.extend(out);
        }

        // Compare with the ideal tone, so that lost or repeated frames show up as drift.
        let ideal = sine(out_rate.into(), heard.len());
        let worst = heard
            .iter()
            .zip(&ideal)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(worst < 0.005, "{src_rate} to {out_rate}: off by {worst}");
    }
}
