//! PatchCable's window. For now it shows made-up devices from [`demo`], so it can be tried on any system.
// `deny`, not `forbid`, because the code that Slint generates needs `unsafe`. Do not write any in this crate.
#![deny(unsafe_code)]

pub mod app;
pub mod demo;
pub mod help;
pub mod layout;
pub mod patchbay;
pub mod rack;
pub mod session;
pub mod shortcuts;
pub mod slint_window;
pub mod storage;
pub mod tray;
