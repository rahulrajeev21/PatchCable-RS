//! PatchCable's audio backends. Each operating system has its own module. Windows does not have one yet.

pub mod buffers;
pub mod gate;
pub mod names;
pub mod wiring;

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "macos")]
pub mod macos;
