//! Carries one cable's audio from a capture thread to an output thread.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

use rtrb::{Consumer, Producer, RingBuffer, chunks::ChunkError};

use crate::backend::AudioFormat;
use crate::mixer::{Frame, Resampler, stereo_frames};

/// How many stereo frames a link can hold.
pub const LINK_CAPACITY: usize = 32_768;

/// The most that the speed may change to follow the source, which is too little to hear.
const MAX_CORRECTION: f64 = 0.003;
/// Seconds over which the backlog is averaged, and over which a wrong backlog is put right.
const SETTLE_TIME: f64 = 2.0;

/// An `f32` that threads can share.
struct AtomicF32(AtomicU32);

impl AtomicF32 {
    fn new(value: f32) -> Self {
        Self(AtomicU32::new(value.to_bits()))
    }
    fn load(&self) -> f32 {
        f32::from_bits(self.0.load(Relaxed))
    }
    fn store(&self, value: f32) {
        self.0.store(value.to_bits(), Relaxed);
    }
}

/// The highest level since it was last read.
pub struct PeakMeter(AtomicU32);

impl Default for PeakMeter {
    fn default() -> Self {
        Self(AtomicU32::new(0))
    }
}

impl PeakMeter {
    /// `peak` must not be negative.
    pub fn record(&self, peak: f32) {
        // Non-negative floats sort the same way as their bits.
        self.0.fetch_max(peak.abs().to_bits(), Relaxed);
    }

    pub fn take(&self) -> f32 {
        f32::from_bits(self.0.swap(0, Relaxed))
    }
}

struct Shared {
    gain: AtomicF32,
    muted: AtomicBool,
    source_rate: AtomicU32,
    /// How many frames arrive at a time.
    source_block: AtomicU32,
}

impl Shared {
    fn effective_gain(&self) -> f32 {
        if self.muted.load(Relaxed) {
            0.0
        } else {
            self.gain.load()
        }
    }
}

/// Changes a link's gain and mute while audio is running.
pub struct LinkControl(Arc<Shared>);

impl LinkControl {
    pub fn set(&self, gain: f32, muted: bool) {
        self.0.gain.store(gain);
        self.0.muted.store(muted, Relaxed);
    }
}

/// The capture thread's end.
pub struct LinkWriter {
    ring: Producer<Frame>,
    shared: Arc<Shared>,
}

/// The output thread's end.
pub struct LinkReader {
    ring: Consumer<Frame>,
    shared: Arc<Shared>,
    resampler: Resampler,
    last_gain: f32,
    /// Waiting for enough audio to play without gaps.
    waiting: bool,
    /// The average backlog, in frames. None until audio plays.
    level: Option<f64>,
}

pub fn link(gain: f32, muted: bool) -> (LinkControl, LinkWriter, LinkReader) {
    let (producer, consumer) = RingBuffer::new(LINK_CAPACITY);
    let shared = Arc::new(Shared {
        gain: AtomicF32::new(gain),
        muted: AtomicBool::new(muted),
        source_rate: AtomicU32::new(0),
        source_block: AtomicU32::new(0),
    });
    let reader = LinkReader {
        ring: consumer,
        last_gain: shared.effective_gain(),
        shared: shared.clone(),
        resampler: Resampler::default(),
        waiting: false,
        level: None,
    };
    let writer = LinkWriter {
        ring: producer,
        shared: shared.clone(),
    };
    (LinkControl(shared), writer, reader)
}

impl LinkWriter {
    /// Stores interleaved samples and returns how many frames fitted. The rest are dropped.
    pub fn push(&mut self, samples: &[f32], format: AudioFormat) -> usize {
        if !format.is_valid() {
            return 0;
        }
        self.shared.source_rate.store(format.sample_rate, Relaxed);
        let frames = samples.len() / format.channels as usize;
        self.shared.source_block.store(frames as u32, Relaxed);
        let chunk = match self.ring.write_chunk_uninit(frames) {
            Ok(chunk) => chunk,
            Err(ChunkError::TooFewSlots(free)) => match self.ring.write_chunk_uninit(free) {
                Ok(chunk) => chunk,
                Err(_) => return 0,
            },
        };
        chunk.fill_from_iter(stereo_frames(samples, format.channels))
    }
}

impl LinkReader {
    /// Adds this link's audio to `out`.
    ///
    /// Two devices never run at exactly the same speed. To avoid gaps, this keeps a small backlog, and plays very
    /// slightly faster or slower to hold it steady. If audio runs out, as when an app pauses, it fades out and
    /// waits for the backlog to build up again. Audio more than about 1/12 of a second behind is dropped.
    pub fn mix_into(&mut self, out: &mut [f32], format: AudioFormat) {
        let rate = self.shared.source_rate.load(Relaxed);
        if rate == 0 || !format.is_valid() {
            return;
        }
        let channels = format.channels as usize;
        let out_frames = out.len() / channels;
        let step = f64::from(rate) / f64::from(format.sample_rate);
        let needed = out_frames as f64 * step;
        let block = f64::from(self.shared.source_block.load(Relaxed));
        // Enough for this block when the next source block is about to arrive, and 2 ms for late threads.
        let low = needed + block / 2.0 + f64::from(rate) / 500.0;
        let high = low + block / 2.0;

        // Nothing is heard yet while starting, so extra delay can be cut. Later, only a long delay is worth a click.
        let is_starting = self.level.is_none();
        let limit = (high + block).max(f64::from(rate) / 12.0);
        let mut backlog = self.ring.slots();
        if backlog as f64 > if is_starting { high } else { limit } {
            if let Ok(chunk) = self.ring.read_chunk(backlog - high as usize) {
                chunk.commit_all();
            }
            backlog = self.ring.slots();
        }

        let target_gain = self.shared.effective_gain();
        if self.waiting {
            if (backlog as f64) < low {
                return;
            }
            self.waiting = false;
            self.last_gain = 0.0;
        }

        // While it converts, the resampler reads a little ahead.
        let ahead = if step == 1.0 && self.resampler.correction == 0.0 {
            0.0
        } else {
            4.0
        };
        let (mut playable, mut gain) = (out_frames, target_gain);
        if (backlog as f64) < needed + ahead {
            self.waiting = true;
            if self.level.take().is_none() {
                return;
            }
            playable = ((backlog as f64 - ahead).max(0.0) / step) as usize;
            gain = 0.0;
        } else {
            let seconds = out_frames as f64 / f64::from(format.sample_rate);
            self.follow(backlog as f64, low, high, seconds, rate);
        }
        let out = &mut out[..playable * channels];

        let Ok(chunk) = self.ring.read_chunk(backlog) else {
            return;
        };
        let mut used = 0;
        let (first, second) = chunk.as_slices();
        let frames = first.iter().chain(second).inspect(|_| used += 1).copied();
        self.resampler
            .mix_into(frames, rate, out, format, (self.last_gain, gain));
        chunk.commit(used);
        self.last_gain = gain;
    }

    /// Adjusts the speed so that the average backlog stays between `low` and `high`.
    fn follow(&mut self, backlog: f64, low: f64, high: f64, seconds: f64, rate: u32) {
        let level = self.level.unwrap_or((low + high) / 2.0);
        let level = level + (backlog - level) * (seconds / SETTLE_TIME).min(1.0);
        self.level = Some(level);
        let error = level - level.clamp(low, high);
        let correction = error / (f64::from(rate) * SETTLE_TIME);
        self.resampler.correction = correction.clamp(-MAX_CORRECTION, MAX_CORRECTION);
    }
}
