//! Single-worker frame pipeline. One outstanding frame, no spin waits.
use alloc::sync::Arc;
use yarixos_rt::{
    Result,
    sync::{Condvar, Mutex},
    thread::{self, JoinHandle},
};

enum Slot<I, O> {
    Idle,
    Pending(I),
    Rendering,
    Ready(O),
    Stop,
}
struct Shared<I, O> {
    slot: Mutex<Slot<I, O>>,
    changed: Condvar,
}

/// A render thread with one owned input and one completion slot.
/// Submit the next frame before presenting the previous one.
pub struct RenderQueue<I, O> {
    shared: Arc<Shared<I, O>>,
    worker: Option<JoinHandle<()>>,
}

impl<I: Send + 'static, O: Send + 'static> RenderQueue<I, O> {
    /// Start a worker. The renderer can retain textures and scratch storage.
    pub fn new(mut draw: impl FnMut(I) -> O + Send + 'static) -> Result<Self> {
        let shared = Arc::new(Shared {
            slot: Mutex::new(Slot::Idle),
            changed: Condvar::new(),
        });
        let s = shared.clone();
        let worker = thread::spawn(move || {
            loop {
                let mut slot = s.slot.lock();
                while !matches!(*slot, Slot::Pending(_) | Slot::Stop) {
                    slot = s.changed.wait(slot);
                }
                if matches!(*slot, Slot::Stop) {
                    break;
                }
                let Slot::Pending(input) = core::mem::replace(&mut *slot, Slot::Rendering) else {
                    unreachable!()
                };
                drop(slot);
                let output = draw(input);
                let mut slot = s.slot.lock();
                if matches!(*slot, Slot::Stop) {
                    break;
                }
                *slot = Slot::Ready(output);
                s.changed.notify_all();
            }
        })?;
        Ok(Self {
            shared,
            worker: Some(worker),
        })
    }

    /// Nonblocking submission. A busy queue returns the original input.
    pub fn submit(&mut self, input: I) -> core::result::Result<(), I> {
        let mut slot = self.shared.slot.lock();
        if !matches!(*slot, Slot::Idle) {
            return Err(input);
        }
        *slot = Slot::Pending(input);
        self.shared.changed.notify_one();
        Ok(())
    }

    /// Collect the completed frame. With wait=false, an unfinished frame
    /// remains queued. An idle queue always returns immediately.
    pub fn collect(&mut self, wait: bool) -> Option<O> {
        let mut slot = self.shared.slot.lock();
        while wait && matches!(*slot, Slot::Pending(_) | Slot::Rendering) {
            slot = self.shared.changed.wait(slot);
        }
        if !matches!(*slot, Slot::Ready(_)) {
            return None;
        }
        let Slot::Ready(output) = core::mem::replace(&mut *slot, Slot::Idle) else {
            unreachable!()
        };
        Some(output)
    }
}
impl<I, O> Drop for RenderQueue<I, O> {
    fn drop(&mut self) {
        *self.shared.slot.lock() = Slot::Stop;
        self.shared.changed.notify_all();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
