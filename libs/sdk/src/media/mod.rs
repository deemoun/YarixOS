//! GUI media jobs. No file reads, process launches or device waits on the UI thread.
pub mod eq;
use crate::{Context, SourceId, dialogs::FileDialog};
use alloc::{string::String, sync::Arc};
use eq::{Equalizer, Mix};
pub use rt::{
    AUDIO_EXTENSIONS, DEFAULT_MP3_RATE, Info, MP3_RATES, Result, SAMPLE_RATE, VIDEO_EXTENSIONS,
    decode,
};
use yarixos_rt::{
    media as rt,
    sync::{Condvar, Mutex},
};

#[derive(Clone, Copy)]
pub enum Kind {
    Audio,
    Video,
}
impl Kind {
    pub fn picker(self) -> FileDialog {
        match self {
            Self::Audio => FileDialog::open()
                .title("Open audio")
                .filter("Audio", AUDIO_EXTENSIONS),
            Self::Video => FileDialog::open()
                .title("Open video")
                .filter("MP4 video", VIDEO_EXTENSIONS),
        }
    }
    /// Blocking entry for CLI programs and workers.
    pub fn launch(self, path: &str) -> Result {
        match self {
            Self::Video => rt::open_video(path),
            Self::Audio => rt::open_audio(path),
        }
        .map(|_| ())
        .map_err(|_| "Cannot start media player")
    }
    /// Open in the system player. Completion reports launch, not playback end.
    pub fn open<M: Clone + 'static>(
        self,
        cx: &Context<M>,
        path: &str,
        done: impl FnOnce(Result) -> M + 'static,
    ) -> yarixos_rt::Result<SourceId> {
        let path = String::from(path);
        job(cx, move || self.launch(&path), done)
    }
}

fn job<M: Clone + 'static, T: Send + 'static>(
    cx: &Context<M>,
    work: impl FnOnce() -> Result<T> + Send + 'static,
    done: impl FnOnce(Result<T>) -> M + 'static,
) -> yarixos_rt::Result<SourceId> {
    cx.background(work, move |r| done(r.unwrap_or(Err("Media worker failed"))))
}

/// Encode the original audio with tags. The destination must be a new file.
pub fn convert_mp3<M: Clone + 'static>(
    cx: &Context<M>,
    path: String,
    dest: String,
    rate: u32,
    done: impl FnOnce(Result) -> M + 'static,
) -> yarixos_rt::Result<SourceId> {
    job(cx, move || rt::encode_mp3(&path, &dest, rate), done)
}

#[derive(Default, Clone, Copy)]
pub struct State {
    pub paused: bool,
    pub frames: u64,
    /// Rounded-up duration in seconds, or zero if unknown.
    pub seconds: u64,
    pub peak: [u32; 2],
}

struct Session {
    state: State,
    mix: Mix,
    stopped: bool,
}
struct Control {
    session: Mutex<Session>,
    ready: Condvar,
}

/// Keep this handle alive while playing. Dropping it requests stop without
/// waiting for the device. A stopped worker still delivers its completion.
pub struct Playback(Arc<Control>);
impl Playback {
    pub fn start<M: Clone + 'static>(
        cx: &Context<M>,
        path: &str,
        start_seconds: u64,
        mix: Mix,
        done: impl FnOnce(Result) -> M + 'static,
    ) -> yarixos_rt::Result<Self> {
        let control = Arc::new(Control {
            session: Mutex::new(Session {
                state: State {
                    frames: start_seconds.saturating_mul(SAMPLE_RATE),
                    ..State::default()
                },
                stopped: false,
                mix,
            }),
            ready: Condvar::new(),
        });
        let worker = control.clone();
        let path = String::from(path);
        job(
            cx,
            move || {
                let mut eq = Equalizer::default();
                let mut output = yarixos_rt::audio::Output::open().map_err(|_| "Audio device unavailable")?;
                rt::decode(&path, start_seconds, |duration, samples| {
                    let mix = {
                        let mut s = worker.session.lock();
                        s.state.seconds = duration.div_ceil(1_000_000);
                        while s.state.paused && !s.stopped {
                            s = worker.ready.wait(s);
                        }
                        if s.stopped {
                            return Err("Stopped");
                        }
                        s.mix
                    };
                    let peak = eq.process(samples, mix);
                    output.write(samples).map_err(|_| "Audio output interrupted")?;
                    let mut s = worker.session.lock();
                    s.state.frames += samples.len() as u64 / 2;
                    s.state.peak = peak;
                    Ok(())
                })?;
                output.drain().map_err(|_| "Audio output interrupted")
            },
            done,
        )?;
        Ok(Self(control))
    }
    pub fn state(&self) -> State {
        self.0.session.lock().state
    }
    pub fn set_mix(&self, mix: Mix) {
        self.0.session.lock().mix = mix;
    }
    pub fn set_paused(&self, paused: bool) {
        self.0.session.lock().state.paused = paused;
        if !paused {
            self.0.ready.notify_all();
        }
    }
    pub fn stop(&self) {
        self.0.session.lock().stopped = true;
        self.0.ready.notify_all();
    }
}
impl Drop for Playback {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Read stream properties and common tags on a worker.
pub fn probe<M: Clone + 'static>(
    cx: &Context<M>,
    path: &str,
    done: impl FnOnce(Result<Info>) -> M + 'static,
) -> yarixos_rt::Result<SourceId> {
    let path = String::from(path);
    job(cx, move || rt::probe(&path), done)
}
