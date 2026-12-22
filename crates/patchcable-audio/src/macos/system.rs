use std::collections::BTreeSet;
use std::rc::{Rc, Weak};

use objc2_core_audio::*;
use patchcable_core::backend::*;

use super::processes::{self, AudioProcess};
use super::property::{self, GLOBAL, INPUT, OUTPUT, SYSTEM};
use super::stream::{RateUpdater, SharedCallback, Stream};
use super::tap::{AGGREGATE_PREFIX, Tap};

/// Talks to Core Audio. Every call can block, so this lives on its own thread.
#[derive(Default)]
pub struct System {
    /// Apps that have played something. They stay listed while paused, so that their cables stay in place.
    known_apps: BTreeSet<u32>,
    app_taps: Vec<(u32, Weak<Tap>)>,
    rates: Vec<RateUpdater>,
}

/// What a stream connects to.
#[derive(Clone, Debug)]
pub enum Target {
    Input(String),
    Output(String),
    /// An app with all its helper processes.
    App(u32),
    /// One process, without the rest of its app.
    Process(u32),
}

fn device(id: &str) -> Result<AudioObjectID, BackendError> {
    property::get_ids(SYSTEM, kAudioHardwarePropertyDevices, GLOBAL)
        .into_iter()
        .find(|d| property::get_string(*d, kAudioDevicePropertyDeviceUID).as_deref() == Some(id))
        .ok_or_else(|| BackendError("The device is not connected".into()))
}

fn open_tap(objects: Vec<AudioObjectID>) -> Result<Rc<Tap>, BackendError> {
    if objects.is_empty() {
        return Err(BackendError("The app is not using audio".into()));
    }
    Tap::new(objects).map(Rc::new)
}

impl System {
    pub fn open(
        &mut self,
        target: &Target,
        callback: SharedCallback,
    ) -> Result<Stream, BackendError> {
        let stream = match target {
            Target::Input(id) => Stream::open(device(id)?, callback, true, None)?,
            Target::Output(id) => Stream::open(device(id)?, callback, false, None)?,
            Target::App(pid) => {
                let objects = processes::of_app(&processes::all(), *pid);
                let tap = open_tap(objects)?;
                self.app_taps.push((*pid, Rc::downgrade(&tap)));
                Stream::open(tap.aggregate, callback, true, Some(tap))?
            }
            Target::Process(pid) => {
                let objects = processes::all().into_iter().filter(|p| p.pid == *pid);
                let tap = open_tap(objects.map(|p| p.object).collect())?;
                Stream::open(tap.aggregate, callback, true, Some(tap))?
            }
        };
        self.rates.push(stream.rate_updater());
        Ok(stream)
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

    pub fn endpoints(&mut self) -> Vec<EndpointInfo> {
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
        endpoints
    }

    pub fn app_sessions(&mut self) -> Vec<AppSessionInfo> {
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
        self.known_apps.iter().map(session).collect()
    }
}
