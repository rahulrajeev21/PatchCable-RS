//! PatchCable's window. With `--demo` it shows made-up devices from [`demo`], so it can be tried on any system.
// `deny`, not `forbid`, because the code that Slint generates needs `unsafe`. Do not write any in this crate.
#![deny(unsafe_code)]

pub mod demo;
pub mod rack;
pub mod session;
pub mod storage;
pub mod tray;
pub mod window;
