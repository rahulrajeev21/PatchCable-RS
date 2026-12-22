//! Core Audio, for macOS 14.4 and later.

mod processes;
mod property;
mod stream;
mod tap;

use std::collections::BTreeSet;
use std::rc::{Rc, Weak};

use objc2_core_audio::*;
use patchcable_core::backend::*;

use self::processes::AudioProcess;
use self::property::{GLOBAL, INPUT, OUTPUT, SYSTEM};
pub use self::stream::Stream;
use self::stream::{Callback, RateUpdater};
use self::tap::{AGGREGATE_PREFIX, Tap};

/// Core Audio. Apps are captured with process taps, which need macOS 14.4 and the user's permission.
///
/// macOS has no public way to send another app to a different output. Capturing an app silences it instead, and the
/// engine plays its sound on the chosen outputs.
#[derive(Default)]
pub struct CoreAudioBackend {
    /// Apps that have played something. They stay listed while paused, so that their cables stay in place.
    known_apps: BTreeSet<u32>,
    app_taps: Vec<(u32, Weak<Tap>)>,
    rates: Vec<RateUpdater>,
}

impl CoreAudioBackend {
    pub fn new() -> Self {
        Self::default()
    }

    /// Captures one process, without the rest of its app.
    pub fn open_process_capture(
        &mut self,
        pid: u32,
        callback: CaptureCallback,
    ) -> Result<Stream, BackendError> {
        let objects = processes::all().into_iter().filter(|p| p.pid == pid);
        let (stream, _) = self.open_tap(objects.map(|p| p.object).collect(), callback)?;
        Ok(stream)
    }

    fn open_tap(
        &mut self,
        objects: Vec<AudioObjectID>,
        callback: CaptureCallback,
    ) -> Result<(Stream, Weak<Tap>), BackendError> {
        if objects.is_empty() {
            return Err(BackendError("The app is not using audio".into()));
        }
        let tap = Rc::new(Tap::new(objects)?);
        let weak = Rc::downgrade(&tap);
        let stream = self.keep(Stream::open(
            tap.aggregate,
            Callback::Capture(callback),
            Some(tap),
        )?);
        Ok((stream, weak))
    }

    fn keep(&mut self, stream: Stream) -> Stream {
        self.rates.push(stream.rate_updater());
        stream
    }

    fn update_open_streams(&mut self, processes: &[AudioProcess]) {
        self.rates.retain(RateUpdater::update);
        self.app_taps.retain(|(app, tap)| {
            let Some(tap) = tap.upgrade() else {
                return false;
            };
            tap.set_processes(processes::of_app(processes, *app));
            true
        });
    }
}

fn device(id: &str) -> Result<AudioObjectID, BackendError> {
    property::get_ids(SYSTEM, kAudioHardwarePropertyDevices, GLOBAL)
        .into_iter()
        .find(|d| property::get_string(*d, kAudioDevicePropertyDeviceUID).as_deref() == Some(id))
        .ok_or_else(|| BackendError("The device is not connected".into()))
}

impl AudioBackend for CoreAudioBackend {
    type Stream = Stream;

    fn endpoints(&mut self) -> Result<Vec<EndpointInfo>, BackendError> {
        let default = |selector| property::get::<AudioObjectID>(SYSTEM, selector, GLOBAL);
        let default_input = default(kAudioHardwarePropertyDefaultInputDevice);
        let default_output = default(kAudioHardwarePropertyDefaultOutputDevice);

        let mut endpoints = Vec::new();
        for id in property::get_ids(SYSTEM, kAudioHardwarePropertyDevices, GLOBAL) {
            let hidden = property::get::<u32>(id, kAudioDevicePropertyIsHidden, GLOBAL) == Some(1);
            let Some(uid) = property::get_string(id, kAudioDevicePropertyDeviceUID) else {
                continue;
            };
            if hidden || uid.starts_with(AGGREGATE_PREFIX) {
                continue;
            }
            let name = property::get_string(id, kAudioObjectPropertyName);
            let name = name.unwrap_or_else(|| "Audio device".into());
            let transport = property::get::<u32>(id, kAudioDevicePropertyTransportType, GLOBAL);
            let is_virtual = transport == Some(kAudioDeviceTransportTypeVirtual);
            let rate = property::sample_rate(id).unwrap_or(48_000);

            let directions = [
                (
                    INPUT,
                    default_input,
                    EndpointKind::HardwareInput,
                    EndpointKind::VirtualInput,
                ),
                (
                    OUTPUT,
                    default_output,
                    EndpointKind::HardwareOutput,
                    EndpointKind::VirtualOutput,
                ),
            ];
            for (scope, default, hardware_kind, virtual_kind) in directions {
                let channels = property::channels(id, scope);
                if channels > 0 {
                    endpoints.push(EndpointInfo {
                        id: uid.clone(),
                        name: name.clone(),
                        kind: if is_virtual {
                            virtual_kind
                        } else {
                            hardware_kind
                        },
                        format: AudioFormat::new(rate, channels),
                        is_default: default == Some(id),
                    });
                }
            }
        }
        Ok(endpoints)
    }

    fn app_sessions(&mut self) -> Result<Vec<AppSessionInfo>, BackendError> {
        let processes = processes::all();
        self.update_open_streams(&processes);

        let own = std::process::id();
        let playing = processes.iter().filter(|p| p.app != own && p.is_playing());
        self.known_apps.extend(playing.map(|p| p.app));
        self.known_apps
            .retain(|app| processes.iter().any(|p| p.app == *app));

        let session = |app: &u32| {
            let device = processes.iter().filter(|p| p.app == *app);
            AppSessionInfo {
                pid: *app,
                name: processes::name(*app),
                endpoint_id: device
                    .copied()
                    .find_map(AudioProcess::device)
                    .unwrap_or_default(),
                peak_level: 0.0,
            }
        };
        Ok(self.known_apps.iter().map(session).collect())
    }

    fn open_capture(
        &mut self,
        device_id: &str,
        callback: CaptureCallback,
    ) -> Result<Stream, BackendError> {
        let stream = Stream::open(device(device_id)?, Callback::Capture(callback), None)?;
        Ok(self.keep(stream))
    }

    fn open_app_capture(
        &mut self,
        pid: u32,
        callback: CaptureCallback,
    ) -> Result<Stream, BackendError> {
        let objects = processes::of_app(&processes::all(), pid);
        let (stream, tap) = self.open_tap(objects, callback)?;
        self.app_taps.push((pid, tap));
        Ok(stream)
    }

    fn open_render(
        &mut self,
        device_id: &str,
        callback: RenderCallback,
    ) -> Result<Stream, BackendError> {
        let stream = Stream::open(device(device_id)?, Callback::Render(callback), None)?;
        Ok(self.keep(stream))
    }

    /// Only `Silenced` is possible. The tap does the silencing, for as long as the app is captured.
    fn set_app_output(&mut self, _pid: u32, output: &AppOutput) -> Result<(), BackendError> {
        match output {
            AppOutput::Silenced => Ok(()),
            AppOutput::Device(_) => Err(BackendError("macOS cannot move an app".into())),
        }
    }

    /// Closing the capture has already done it.
    fn restore_app_output(&mut self, _pid: u32) -> Result<(), BackendError> {
        Ok(())
    }
}
