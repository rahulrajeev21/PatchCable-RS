//! Reads and writes Core Audio object properties.

use std::ffi::c_void;
use std::mem::{MaybeUninit, size_of};
use std::ptr::{NonNull, null};

use objc2_core_audio::*;
use objc2_core_audio_types::{AudioBuffer, AudioBufferList};
use objc2_core_foundation::{CFRetained, CFString};
use patchcable_core::backend::BackendError;

use crate::names::status;

pub const GLOBAL: AudioObjectPropertyScope = kAudioObjectPropertyScopeGlobal;
pub const INPUT: AudioObjectPropertyScope = kAudioObjectPropertyScopeInput;
pub const OUTPUT: AudioObjectPropertyScope = kAudioObjectPropertyScopeOutput;
pub const SYSTEM: AudioObjectID = kAudioObjectSystemObject as AudioObjectID;

pub fn check(what: &str, code: i32) -> Result<(), BackendError> {
    if code == 0 {
        Ok(())
    } else {
        Err(BackendError(format!("{what} failed: {}", status(code))))
    }
}

/// # Safety
/// Any bytes that Core Audio returns must be a valid value of the type.
pub unsafe trait Plain: Copy {}
unsafe impl Plain for u32 {}
unsafe impl Plain for i32 {}
unsafe impl Plain for f64 {}
unsafe impl Plain for *const CFString {}

fn address(
    selector: AudioObjectPropertySelector,
    scope: AudioObjectPropertyScope,
) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress {
        mSelector: selector,
        mScope: scope,
        mElement: kAudioObjectPropertyElementMain,
    }
}

pub fn get<T: Plain>(
    object: AudioObjectID,
    selector: AudioObjectPropertySelector,
    scope: AudioObjectPropertyScope,
) -> Option<T> {
    let address = address(selector, scope);
    let mut value = MaybeUninit::<T>::uninit();
    let mut size = size_of::<T>() as u32;
    // SAFETY: `size` is the size of `value`, and `T: Plain` accepts any bytes that are written.
    unsafe {
        let code = AudioObjectGetPropertyData(
            object,
            NonNull::from(&address),
            0,
            null(),
            NonNull::from(&mut size),
            NonNull::from(&mut value).cast(),
        );
        (code == 0 && size as usize == size_of::<T>()).then(|| value.assume_init())
    }
}

/// Reads a property of any size into memory aligned for every type used here.
fn get_bytes(
    object: AudioObjectID,
    selector: AudioObjectPropertySelector,
    scope: AudioObjectPropertyScope,
) -> Option<(Vec<u64>, usize)> {
    let address = address(selector, scope);
    let mut size = 0u32;
    // SAFETY: the pointers are valid, and the data call is told how much room there is.
    unsafe {
        let address = NonNull::from(&address);
        if AudioObjectGetPropertyDataSize(object, address, 0, null(), NonNull::from(&mut size)) != 0
        {
            return None;
        }
        let mut data = vec![0u64; (size as usize).div_ceil(8).max(1)];
        let code = AudioObjectGetPropertyData(
            object,
            address,
            0,
            null(),
            NonNull::from(&mut size),
            NonNull::from(data.as_mut_slice()).cast(),
        );
        (code == 0).then_some((data, size as usize))
    }
}

/// A list of objects. Empty if it cannot be read.
pub fn get_ids(
    object: AudioObjectID,
    selector: AudioObjectPropertySelector,
    scope: AudioObjectPropertyScope,
) -> Vec<AudioObjectID> {
    let Some((data, size)) = get_bytes(object, selector, scope) else {
        return Vec::new();
    };
    let ids = data
        .iter()
        .flat_map(|pair| [*pair as u32, (*pair >> 32) as u32]);
    ids.take(size / size_of::<AudioObjectID>()).collect()
}

pub fn get_string(object: AudioObjectID, selector: AudioObjectPropertySelector) -> Option<String> {
    let string: *const CFString = get(object, selector, GLOBAL)?;
    let string = NonNull::new(string.cast_mut())?;
    // SAFETY: the caller owns strings returned by Core Audio properties.
    Some(unsafe { CFRetained::from_raw(string) }.to_string())
}

/// Sets a property from a value whose layout Core Audio expects for it.
///
/// # Safety
/// `data` must point to `size` bytes that are right for this property.
pub unsafe fn set_raw(
    object: AudioObjectID,
    selector: AudioObjectPropertySelector,
    scope: AudioObjectPropertyScope,
    data: NonNull<c_void>,
    size: usize,
) -> i32 {
    let address = address(selector, scope);
    // SAFETY: promised by the caller.
    unsafe {
        AudioObjectSetPropertyData(
            object,
            NonNull::from(&address),
            0,
            null(),
            size as u32,
            data,
        )
    }
}

/// How many channels a device has in one direction.
pub fn channels(device: AudioObjectID, scope: AudioObjectPropertyScope) -> u32 {
    let Some((data, size)) = get_bytes(device, kAudioDevicePropertyStreamConfiguration, scope)
    else {
        return 0;
    };
    if size < size_of::<u32>() {
        return 0;
    }
    let list = data.as_ptr().cast::<AudioBufferList>();
    // SAFETY: Core Audio wrote an `AudioBufferList`. The count is limited to what fits in `size` bytes.
    unsafe {
        let first = (&raw const (*list).mBuffers).cast::<AudioBuffer>();
        let offset = first.byte_offset_from(list) as usize;
        let room = size.saturating_sub(offset) / size_of::<AudioBuffer>();
        let count = ((&raw const (*list).mNumberBuffers).read() as usize).min(room);
        (0..count)
            .map(|i| first.add(i).read().mNumberChannels)
            .sum()
    }
}

pub fn sample_rate(device: AudioObjectID) -> Option<u32> {
    get::<f64>(device, kAudioDevicePropertyNominalSampleRate, GLOBAL)
        .map(|rate| rate.round() as u32)
        .filter(|rate| *rate > 0)
}
