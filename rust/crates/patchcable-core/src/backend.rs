//! What the engine needs from each operating system.

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AudioFormat {
    pub sample_rate: u32,
    pub channels: u32,
}

impl AudioFormat {
    pub const fn new(sample_rate: u32, channels: u32) -> Self {
        Self {
            sample_rate,
            channels,
        }
    }

    pub fn is_valid(self) -> bool {
        self.sample_rate > 0 && self.channels > 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndpointKind {
    HardwareInput,
    HardwareOutput,
    VirtualInput,
    VirtualOutput,
}

/// An audio device.
#[derive(Clone, Debug, PartialEq)]
pub struct EndpointInfo {
    pub id: String,
    pub name: String,
    pub kind: EndpointKind,
    pub format: AudioFormat,
    pub is_default: bool,
}

/// An application that is playing audio.
#[derive(Clone, Debug, PartialEq)]
pub struct AppSessionInfo {
    pub pid: u32,
    pub name: String,
    pub endpoint_id: String,
    pub peak_level: f32,
}

/// What the operating system should do with an app's own sound.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppOutput {
    /// Play it on this device.
    Device(String),
    /// Do not let it be heard, but keep it capturable: the engine plays its own copies.
    Silenced,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackendError(pub String);

impl fmt::Display for BackendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for BackendError {}

/// Receives interleaved captured samples on an audio thread.
pub type CaptureCallback = Box<dyn FnMut(&[f32], AudioFormat) + Send>;
/// Fills an interleaved output buffer on an audio thread. It overwrites the whole buffer.
pub type RenderCallback = Box<dyn FnMut(&mut [f32], AudioFormat) + Send>;

pub trait AudioBackend {
    /// An open stream. Dropping it must stop the callback, and only return once the callback has finished.
    type Stream;

    fn endpoints(&mut self) -> Result<Vec<EndpointInfo>, BackendError>;
    fn app_sessions(&mut self) -> Result<Vec<AppSessionInfo>, BackendError>;

    fn open_capture(
        &mut self,
        device_id: &str,
        callback: CaptureCallback,
    ) -> Result<Self::Stream, BackendError>;
    fn open_app_capture(
        &mut self,
        pid: u32,
        callback: CaptureCallback,
    ) -> Result<Self::Stream, BackendError>;
    fn open_render(
        &mut self,
        device_id: &str,
        callback: RenderCallback,
    ) -> Result<Self::Stream, BackendError>;

    /// Changes where an app's own sound goes. Return an error if the system cannot do it.
    fn set_app_output(&mut self, pid: u32, output: &AppOutput) -> Result<(), BackendError>;
    /// Undoes every `set_app_output` for this app. The app may already have exited.
    fn restore_app_output(&mut self, pid: u32) -> Result<(), BackendError>;
}
