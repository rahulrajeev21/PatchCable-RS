//! PatchCable's audio backends. Each operating system has its own module, and only macOS has one so far.

pub mod buffers;
pub mod gate;
pub mod names;

#[cfg(target_os = "macos")]
pub mod macos;
