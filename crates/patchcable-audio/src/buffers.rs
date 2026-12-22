//! Converts between Core Audio's one-buffer-per-channel layout and interleaved stereo. Real-time safe.

/// How many stereo frames fit in a scratch buffer. Longer blocks are handled in pieces.
pub const SCRATCH_FRAMES: usize = 4096;

pub fn scratch() -> Box<[f32]> {
    vec![0.0; SCRATCH_FRAMES * 2].into()
}

/// Interleaves two channels and passes them on, in pieces that fit `scratch`.
pub fn interleave(left: &[f32], right: &[f32], scratch: &mut [f32], mut each: impl FnMut(&[f32])) {
    let frames = scratch.len() / 2;
    for (left, right) in left.chunks(frames).zip(right.chunks(frames)) {
        let used = left.len().min(right.len()) * 2;
        for ((pair, l), r) in scratch.chunks_exact_mut(2).zip(left).zip(right) {
            pair.copy_from_slice(&[*l, *r]);
        }
        each(&scratch[..used]);
    }
}

/// Asks for interleaved audio in pieces that fit `scratch`, and splits it into two channels.
pub fn deinterleave(
    left: &mut [f32],
    right: &mut [f32],
    scratch: &mut [f32],
    mut fill: impl FnMut(&mut [f32]),
) {
    let frames = scratch.len() / 2;
    for (left, right) in left.chunks_mut(frames).zip(right.chunks_mut(frames)) {
        let used = left.len().min(right.len()) * 2;
        fill(&mut scratch[..used]);
        for ((pair, l), r) in scratch.chunks_exact(2).zip(left).zip(right) {
            *l = pair[0];
            *r = pair[1];
        }
    }
}
