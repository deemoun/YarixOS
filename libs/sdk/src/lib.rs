//! Public Rust API for YarixOS desktop applications.
#![no_std]

pub use yarixos_app::{Context, WindowOptions, dialogs, run};
pub use yarixos_rt::{entry, launch};

/// Short PCM clips for notifications and sound effects.
pub mod audio {
    /// Play up to one second of interleaved stereo i16 samples at 48 kHz.
    /// Blocks until playback completes; call from a worker in a GUI application.
    pub use yarixos_rt::sys::audio_play as play;
}
pub use yarixos_ui as ui;

/// Common imports for a single-window application.
pub mod prelude {
    pub use crate::{Context, WindowOptions, run};
    pub use crate::ui::{App, Icon, Ui, WidgetId};
}
