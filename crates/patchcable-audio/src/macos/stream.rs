//! Runs a callback on a device's real-time audio thread.

use std::ffi::c_void;
use std::mem::{offset_of, size_of};
use std::ptr::NonNull;
use std::rc::Rc;
use std::slice;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use objc2_core_audio::*;
use objc2_core_audio_types::{AudioBuffer, AudioBufferList, AudioTimeStamp};
use patchcable_core::backend::{AudioFormat, BackendError, CaptureCallback, RenderCallback};

use super::property::{self, INPUT, OUTPUT, check};
use super::tap::Tap;
use crate::buffers::{deinterleave, interleave, scratch};
use crate::gate::Gate;

pub enum Callback {
    Capture(CaptureCallback),
    Render(RenderCallback),
}

/// The main thread can close this without waiting for Core Audio.
pub type SharedCallback = Arc<Gate<Callback>>;

/// Belongs to the audio thread while the stream runs.
struct Context {
    callback: SharedCallback,
    scratch: Box<[f32]>,
    sample_rate: Arc<AtomicU32>,
}

/// An open stream. Dropping it stops the audio.
pub struct Stream {
    // Fields drop in this order: the audio stops before the tap goes.
    io: Io,
    _tap: Option<Rc<Tap>>,
}

struct Io {
    device: AudioObjectID,
    proc_id: AudioDeviceIOProcID,
    context: *mut Context,
    sample_rate: Arc<AtomicU32>,
}

/// Lets the backend keep a stream's sample rate up to date.
pub struct RateUpdater {
    device: AudioObjectID,
    sample_rate: std::sync::Weak<AtomicU32>,
}

impl RateUpdater {
    /// Returns false once the stream is closed.
    pub fn update(&self) -> bool {
        let Some(shared) = self.sample_rate.upgrade() else {
            return false;
        };
        if let Some(rate) = property::sample_rate(self.device) {
            shared.store(rate, Relaxed);
        }
        true
    }
}

impl Stream {
    pub fn open(
        device: AudioObjectID,
        callback: SharedCallback,
        captures: bool,
        tap: Option<Rc<Tap>>,
    ) -> Result<Self, BackendError> {
        let rate = property::sample_rate(device)
            .ok_or_else(|| BackendError("The device has no sample rate".into()))?;
        let unused = if captures { OUTPUT } else { INPUT };
        let sample_rate = Arc::new(AtomicU32::new(rate));
        let context = Box::into_raw(Box::new(Context {
            callback,
            scratch: scratch(),
            sample_rate: sample_rate.clone(),
        }));
        // From here on, dropping `io` cleans up.
        let mut io = Io {
            device,
            proc_id: None,
            context,
            sample_rate,
        };
        // SAFETY: `io_proc` expects a `Context`, which lives until the callback has been destroyed.
        unsafe {
            let proc_id = NonNull::from(&mut io.proc_id);
            let code = AudioDeviceCreateIOProcID(device, Some(io_proc), context.cast(), proc_id);
            check("Opening the device", code)?;
            turn_off_streams(device, io.proc_id, unused);
            check("Starting the device", AudioDeviceStart(device, io.proc_id))?;
        }
        Ok(Self { io, _tap: tap })
    }

    pub fn rate_updater(&self) -> RateUpdater {
        RateUpdater {
            device: self.io.device,
            sample_rate: Arc::downgrade(&self.io.sample_rate),
        }
    }
}

impl Drop for Io {
    fn drop(&mut self) {
        // SAFETY: called off the audio thread, stopping and destroying wait for a running callback, so nothing
        // uses the context afterwards. Errors mean that the device is already gone.
        unsafe {
            if self.proc_id.is_some() {
                AudioDeviceStop(self.device, self.proc_id);
                AudioDeviceDestroyIOProcID(self.device, self.proc_id);
            }
            drop(Box::from_raw(self.context));
        }
    }
}

/// Tells the device that a callback does not use one direction. Without this, playing to a headset would also turn
/// on its microphone.
unsafe fn turn_off_streams(
    device: AudioObjectID,
    proc_id: AudioDeviceIOProcID,
    scope: AudioObjectPropertyScope,
) {
    let count = property::get_ids(device, kAudioDevicePropertyStreams, scope).len();
    let Some(proc_id) = proc_id.filter(|_| count > 0) else {
        return;
    };
    // An `AudioHardwareIOProcStreamUsage` with `count` entries that are all 0, which means off.
    let size = offset_of!(AudioHardwareIOProcStreamUsage, mStreamIsOn) + count * size_of::<u32>();
    let mut usage = vec![0u64; size.div_ceil(8)];
    let head = usage.as_mut_ptr().cast::<AudioHardwareIOProcStreamUsage>();
    // SAFETY: `usage` is aligned and long enough for the header and every entry.
    unsafe {
        (&raw mut (*head).mIOProc).write(NonNull::new_unchecked(proc_id as *mut c_void));
        (&raw mut (*head).mNumberStreams).write(count as u32);
        let data = NonNull::from(usage.as_mut_slice()).cast();
        // If this fails, the stream still works.
        property::set_raw(
            device,
            kAudioDevicePropertyIOProcStreamUsage,
            scope,
            data,
            size,
        );
    }
}

/// The buffers of a list.
unsafe fn buffers<'a>(list: NonNull<AudioBufferList>) -> &'a [AudioBuffer] {
    // SAFETY: Core Audio passes a list that has `mNumberBuffers` entries.
    unsafe {
        let list = list.as_ptr();
        let first = (&raw const (*list).mBuffers).cast::<AudioBuffer>();
        slice::from_raw_parts(first, (*list).mNumberBuffers as usize)
    }
}

/// A buffer's samples, or nothing if its stream is off.
unsafe fn samples<'a>(buffer: &AudioBuffer) -> Option<&'a mut [f32]> {
    if buffer.mData.is_null() || buffer.mNumberChannels == 0 {
        return None;
    }
    let len = buffer.mDataByteSize as usize / size_of::<f32>();
    // SAFETY: Core Audio gives callbacks 32-bit float samples, and each buffer is separate.
    Some(unsafe { slice::from_raw_parts_mut(buffer.mData.cast(), len) })
}

enum Block<'a> {
    /// Samples and channel count.
    Interleaved(&'a mut [f32], u32),
    /// Left and right.
    Separate(&'a mut [f32], &'a mut [f32]),
}

/// The block to use from a list: the first stream that is on, or the first two if they are one channel each.
unsafe fn block<'a>(list: NonNull<AudioBufferList>) -> Option<Block<'a>> {
    // SAFETY: promised by the caller, and the two buffers are different ones.
    unsafe {
        let on = buffers(list).iter();
        let mut on = on.filter_map(|b| samples(b).map(|s| (s, b.mNumberChannels)));
        match (on.next()?, on.next()) {
            ((left, 1), Some((right, 1))) => Some(Block::Separate(left, right)),
            ((all, channels), _) => Some(Block::Interleaved(all, channels)),
        }
    }
}

unsafe extern "C-unwind" fn io_proc(
    _device: AudioObjectID,
    _now: NonNull<AudioTimeStamp>,
    input: NonNull<AudioBufferList>,
    _input_time: NonNull<AudioTimeStamp>,
    output: NonNull<AudioBufferList>,
    _output_time: NonNull<AudioTimeStamp>,
    context: *mut c_void,
) -> i32 {
    // SAFETY: this is the context given to `AudioDeviceCreateIOProcID`, and only this thread uses it.
    let context = unsafe { &mut *context.cast::<Context>() };
    let rate = context.sample_rate.load(Relaxed);
    let scratch = &mut context.scratch;
    // SAFETY: the lists come from Core Audio. Output buffers start out silent.
    context.callback.run(|callback| match callback {
        Callback::Capture(callback) => match unsafe { block(input) } {
            Some(Block::Separate(left, right)) => {
                let format = AudioFormat::new(rate, 2);
                interleave(left, right, scratch, |piece| callback(piece, format));
            }
            Some(Block::Interleaved(all, channels)) => {
                callback(all, AudioFormat::new(rate, channels));
            }
            None => {}
        },
        Callback::Render(callback) => match unsafe { block(output) } {
            Some(Block::Separate(left, right)) => {
                let format = AudioFormat::new(rate, 2);
                deinterleave(left, right, scratch, |piece| callback(piece, format));
            }
            Some(Block::Interleaved(all, channels)) => {
                callback(all, AudioFormat::new(rate, channels));
            }
            None => {}
        },
    });
    0
}
