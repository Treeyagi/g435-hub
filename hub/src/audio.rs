//! Volume and mute of the G435 audio devices: Windows Core Audio or PipeWire/PulseAudio.

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Headphones,
    Microphone,
}

#[derive(Clone, Copy, Default, PartialEq, Debug, serde::Serialize)]
pub struct Level {
    pub volume: f32,
    pub muted: bool,
}

#[cfg(windows)]
#[path = "audio_windows.rs"]
mod sys;
#[cfg(target_os = "linux")]
#[path = "audio_linux.rs"]
mod sys;

pub use sys::{Endpoint, find, init_com};
