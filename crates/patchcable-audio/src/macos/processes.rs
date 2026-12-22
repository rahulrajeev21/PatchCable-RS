//! Finds the processes that use audio, and the app that each belongs to.
//!
//! Browsers and many other apps play sound from helper processes. macOS records which app is responsible for each
//! process, and System Settings uses that for permissions, but the function to read it is not documented. If a
//! later macOS removes it, helpers show up as separate apps.

use std::ffi::c_void;
use std::sync::OnceLock;

use objc2_core_audio::*;

use super::property::{self, GLOBAL, OUTPUT, SYSTEM};
use crate::names::app_name;

#[derive(Clone, Copy, Debug)]
pub struct AudioProcess {
    /// Core Audio's object for the process.
    pub object: AudioObjectID,
    pub pid: u32,
    /// The process id of the app that the process belongs to. An app belongs to itself.
    pub app: u32,
}

impl AudioProcess {
    pub fn is_playing(self) -> bool {
        property::get::<u32>(self.object, kAudioProcessPropertyIsRunningOutput, GLOBAL) == Some(1)
    }

    /// The unique id of the device that it plays on.
    pub fn device(self) -> Option<String> {
        let devices = property::get_ids(self.object, kAudioProcessPropertyDevices, OUTPUT);
        property::get_string(*devices.first()?, kAudioDevicePropertyDeviceUID)
    }
}

pub fn all() -> Vec<AudioProcess> {
    property::get_ids(SYSTEM, kAudioHardwarePropertyProcessObjectList, GLOBAL)
        .into_iter()
        .filter_map(|object| {
            let pid: i32 = property::get(object, kAudioProcessPropertyPID, GLOBAL)?;
            let pid = u32::try_from(pid).ok()?;
            Some(AudioProcess {
                object,
                pid,
                app: responsible_app(pid),
            })
        })
        .collect()
}

/// The processes to capture for an app.
pub fn of_app(processes: &[AudioProcess], app: u32) -> Vec<AudioObjectID> {
    let belongs = |p: &&AudioProcess| p.app == app || p.pid == app;
    processes.iter().filter(belongs).map(|p| p.object).collect()
}

fn responsible_app(pid: u32) -> u32 {
    type Lookup = unsafe extern "C" fn(libc::pid_t) -> libc::pid_t;
    static LOOKUP: OnceLock<Option<Lookup>> = OnceLock::new();
    let lookup = LOOKUP.get_or_init(|| {
        let name = c"responsibility_get_pid_responsible_for_pid";
        // SAFETY: the name is a C string, and the function has had this signature since macOS 10.14.
        unsafe {
            let found = libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr());
            (!found.is_null()).then(|| std::mem::transmute::<*mut c_void, Lookup>(found))
        }
    });
    let found = lookup.map(|lookup| unsafe { lookup(pid as libc::pid_t) });
    match found.map(u32::try_from) {
        Some(Ok(app)) if app > 1 => app,
        _ => pid,
    }
}

pub fn name(pid: u32) -> String {
    let mut path = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the buffer is as long as stated.
    let len = unsafe {
        libc::proc_pidpath(
            pid as libc::pid_t,
            path.as_mut_ptr().cast(),
            path.len() as u32,
        )
    };
    match usize::try_from(len) {
        Ok(len) if len > 0 => app_name(&String::from_utf8_lossy(&path[..len])).to_owned(),
        _ => format!("Process {pid}"),
    }
}
