//! A process tap and the private aggregate device that it is read through.

use std::cell::Cell;
use std::ptr::NonNull;
use std::thread::sleep;
use std::time::Duration;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, Message};
use objc2_core_audio::*;
use objc2_core_foundation::CFDictionary;
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};
use patchcable_core::backend::BackendError;

use super::property::{self, GLOBAL, INPUT, check};

/// Every aggregate device made here has a unique id that starts with this, so that they can be left out of lists.
pub const AGGREGATE_PREFIX: &str = "PatchCable.tap.";

/// Captures some processes, and silences them for as long as something reads the capture.
///
/// macOS removes both objects if PatchCable exits without cleaning up, so a crash does not leave apps silent.
pub struct Tap {
    description: Retained<CATapDescription>,
    tap: AudioObjectID,
    pub aggregate: AudioObjectID,
    processes: Cell<Vec<AudioObjectID>>,
}

fn numbers(ids: &[AudioObjectID]) -> Retained<NSArray<NSNumber>> {
    let numbers: Vec<_> = ids.iter().map(|id| NSNumber::new_u32(*id)).collect();
    NSArray::from_retained_slice(&numbers)
}

impl Tap {
    pub fn new(processes: Vec<AudioObjectID>) -> Result<Self, BackendError> {
        // SAFETY: the calls match the declarations in Apple's header.
        let description = unsafe {
            let description = CATapDescription::initStereoMixdownOfProcesses(
                CATapDescription::alloc(),
                &numbers(&processes),
            );
            description.setName(&NSString::from_str("PatchCable"));
            description.setPrivate(true);
            description.setMuteBehavior(CATapMuteBehavior::MutedWhenTapped);
            description
        };
        let mut tap = kAudioObjectUnknown;
        // SAFETY: `tap` is valid for the call to write to.
        let code = unsafe { AudioHardwareCreateProcessTap(Some(&description), &mut tap) };
        check("Capturing the app", code)?;

        // Dropped on an early return, which destroys the tap.
        let mut this = Self {
            description,
            tap,
            aggregate: kAudioObjectUnknown,
            processes: Cell::new(processes),
        };
        this.create_aggregate()?;
        Ok(this)
    }

    fn create_aggregate(&mut self) -> Result<(), BackendError> {
        // SAFETY: a plain getter.
        let uuid = unsafe { self.description.UUID() }.UUIDString();
        let uid = NSString::from_str(&format!("{AGGREGATE_PREFIX}{uuid}"));
        let yes = NSNumber::new_bool(true);
        let key = |key: &std::ffi::CStr| NSString::from_str(&key.to_string_lossy());

        let sub_tap: Retained<NSDictionary<NSString, AnyObject>> = NSDictionary::from_slices(
            &[
                &*key(kAudioSubTapUIDKey),
                &*key(kAudioSubTapDriftCompensationKey),
            ],
            &[as_object(&*uuid), as_object(&*yes)],
        );
        let sub_taps = NSArray::from_retained_slice(&[sub_tap]);
        let settings: Retained<NSDictionary<NSString, AnyObject>> = NSDictionary::from_slices(
            &[
                &*key(kAudioAggregateDeviceNameKey),
                &*key(kAudioAggregateDeviceUIDKey),
                &*key(kAudioAggregateDeviceIsPrivateKey),
                &*key(kAudioAggregateDeviceTapAutoStartKey),
                &*key(kAudioAggregateDeviceTapListKey),
            ],
            &[
                as_object(&*NSString::from_str("PatchCable")),
                as_object(&*uid),
                as_object(&*yes),
                as_object(&*yes),
                as_object(&*sub_taps),
            ],
        );
        // SAFETY: `NSDictionary` and `CFDictionary` are the same type to the system, and `aggregate` is writable.
        let code = unsafe {
            let settings = &*Retained::as_ptr(&settings).cast::<CFDictionary>();
            AudioHardwareCreateAggregateDevice(settings, NonNull::from(&mut self.aggregate))
        };
        check("Creating the capture device", code)?;

        // It can take a moment before a new device has its streams.
        for _ in 0..100 {
            if property::channels(self.aggregate, INPUT) > 0
                && property::sample_rate(self.aggregate).is_some()
            {
                return Ok(());
            }
            sleep(Duration::from_millis(10));
        }
        Err(BackendError("The capture device did not start".into()))
    }

    /// Changes which processes are captured, for when an app starts or stops a helper.
    pub fn set_processes(&self, processes: Vec<AudioObjectID>) {
        let current = self.processes.take();
        if processes.is_empty() || current == processes {
            self.processes.set(current);
            return;
        }
        // SAFETY: the property holds a pointer to a `CATapDescription`, which lives as long as `self`.
        let code = unsafe {
            self.description.setProcesses(&numbers(&processes));
            let mut description = Retained::as_ptr(&self.description);
            property::set_raw(
                self.tap,
                kAudioTapPropertyDescription,
                GLOBAL,
                NonNull::from(&mut description).cast(),
                size_of_val(&description),
            )
        };
        // Left as it was on failure, so that the next refresh tries again.
        self.processes
            .set(if code == 0 { processes } else { current });
    }
}

fn as_object<T: Message>(object: &T) -> &AnyObject {
    // SAFETY: every Objective-C object is an `AnyObject`.
    unsafe { &*(object as *const T).cast() }
}

impl Drop for Tap {
    fn drop(&mut self) {
        // SAFETY: both were created here, and nothing uses them any more. Errors mean they are already gone.
        unsafe {
            if self.aggregate != kAudioObjectUnknown {
                AudioHardwareDestroyAggregateDevice(self.aggregate);
            }
            AudioHardwareDestroyProcessTap(self.tap);
        }
    }
}
