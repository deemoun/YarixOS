//! Public Rust API for YarixOS desktop applications.
#![no_std]

extern crate alloc;

pub mod media;
pub use yarixos_gfx as gfx;
pub use yarixos_app::{accelerator, render_queue::RenderQueue, Context, SourceId, WindowOptions, dialogs, game, run};
pub use yarixos_rt::heap::{AllocationStats, allocation_stats};
pub use yarixos_rt::{Error, Result, entry, launch, process::args};

/// Short PCM clips for notifications and sound effects.
pub mod audio {
    pub use crate::media::eq;
    pub use yarixos_rt::audio::{Output, Playback as BufferedOutput};
    /// Play up to one second of interleaved stereo i16 samples at 48 kHz.
    /// Blocks until playback completes; call from a worker in a GUI application.
    pub use yarixos_rt::sys::audio_play as play;
}
pub use yarixos_ui as ui;

/// Common imports for a single-window application.
pub mod prelude {
    pub use crate::ui::{App, Icon, Ui, WidgetId};
    pub use crate::{Context, WindowOptions, run};
}
