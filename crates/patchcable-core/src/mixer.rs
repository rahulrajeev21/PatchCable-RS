//! Sample-rate conversion, gain, peak and clamp. Everything here is safe to call on an audio thread.

use crate::backend::AudioFormat;

/// A left and a right sample.
pub type Frame = [f32; 2];

/// Reads interleaved samples as stereo. Mono is copied to both sides; channels after the second are ignored.
pub fn stereo_frames(samples: &[f32], channels: u32) -> impl Iterator<Item = Frame> + '_ {
    samples
        .chunks_exact(channels.max(1) as usize)
        .map(|c| [c[0], *c.get(1).unwrap_or(&c[0])])
}

fn add_frame(out: &mut [f32], [left, right]: Frame) {
    if let [mono] = out {
        *mono += 0.5 * (left + right);
    } else {
        out[0] += left;
        out[1] += right;
    }
}

pub fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0, |peak, s| peak.max(s.abs()))
}

pub fn clamp(samples: &mut [f32]) {
    for s in samples {
        *s = s.clamp(-1.0, 1.0);
    }
}

/// Linear sample-rate converter for one cable. It keeps its position between calls, so consecutive blocks join up.
#[derive(Default)]
pub struct Resampler {
    /// The two source frames around the current position.
    around: Option<(Frame, Frame)>,
    /// Where the next output frame falls between them: 0 is the first, 1 is the second.
    position: f64,
    /// How much faster than normal to use up the source: 0.001 is 0.1%. Changing it does not cause clicks.
    pub correction: f64,
}

impl Resampler {
    /// Adds source frames to `out`, converted to its format, with gain moving from `gain.0` to `gain.1` across
    /// the block. It takes only the frames it needs from `source`. If `source` runs out, the rest of `out` is
    /// left as it was. Returns the number of frames written.
    pub fn mix_into(
        &mut self,
        mut source: impl Iterator<Item = Frame>,
        source_rate: u32,
        out: &mut [f32],
        out_format: AudioFormat,
        gain: (f32, f32),
    ) -> usize {
        if source_rate == 0 || !out_format.is_valid() {
            return 0;
        }
        let step = f64::from(source_rate) / f64::from(out_format.sample_rate);
        let step = step * (1.0 + self.correction);
        // Once it has started between frames, it has to continue there.
        let copy = step == 1.0 && self.around.is_none();
        let channels = out_format.channels as usize;
        let gain_step = (gain.1 - gain.0) / (out.len() / channels).max(1) as f32;

        let mut written = 0;
        for out_frame in out.chunks_exact_mut(channels) {
            let next = if copy {
                source.next()
            } else {
                self.next_frame(&mut source, step)
            };
            let Some([left, right]) = next else { break };
            let gain = gain.0 + gain_step * written as f32;
            add_frame(out_frame, [left * gain, right * gain]);
            written += 1;
        }
        written
    }

    fn next_frame(&mut self, source: &mut impl Iterator<Item = Frame>, step: f64) -> Option<Frame> {
        while self.around.is_none() || self.position >= 1.0 {
            let next = source.next()?;
            match self.around {
                Some((_, last)) => {
                    self.around = Some((last, next));
                    self.position -= 1.0;
                }
                // The first frame has nothing before it, so start exactly on it.
                None => {
                    self.around = Some((next, next));
                    self.position = 1.0;
                }
            }
        }
        let (a, b) = self.around?;
        let t = self.position as f32;
        self.position += step;
        Some([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t])
    }
}
