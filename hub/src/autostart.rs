//! Start at login, straight into the tray (`--tray`).

#[cfg(windows)]
#[path = "autostart_windows.rs"]
mod sys;
#[cfg(target_os = "linux")]
#[path = "autostart_linux.rs"]
mod sys;

pub use sys::{enabled, set};
