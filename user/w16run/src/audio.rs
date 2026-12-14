//! Bounded playback queue. Only the worker touches the mixer stream.
use alloc::{collections::VecDeque, sync::Arc, vec::Vec};
use yarixos_rt::{
    audio::Output,
    sync::{Condvar, Mutex},
    thread,
};

pub struct Player {
    shared: Arc<Shared>,
    worker: Option<thread::JoinHandle<()>>,
}
struct Shared {
    state: Mutex<Queue>,
    changed: Condvar,
}
#[derive(Default)]
struct Queue {
    packets: VecDeque<(u64, Vec<i16>, bool)>,
    samples: usize,
    epoch: u64,
    next: u64,
    done: u64,
    failed: bool,
    closed: bool,
}
impl Player {
    pub fn open() -> Option<Self> {
        let mut output = Output::open().ok()?;
        let shared = Arc::new(Shared {
            state: Mutex::new(Queue::default()),
            changed: Condvar::new(),
        });
        let s = shared.clone();
        let worker = thread::spawn(move || {
            loop {
                let mut q = s.state.lock();
                while q.packets.is_empty() && !q.closed {
                    q = s.changed.wait(q)
                }
                let Some((id, samples, sync)) = q.packets.pop_front() else {
                    drop(q);
                    let _ = output.drain();
                    return;
                };
                let epoch = q.epoch;
                q.samples -= samples.len();
                drop(q);
                let mut failed = false;
                for block in samples.chunks(1920) {
                    if s.state.lock().epoch != epoch {
                        break;
                    }
                    if output.write(block).is_err() {
                        failed = true;
                        break;
                    }
                }
                if sync && !failed {
                    failed = output.drain().is_err()
                }
                let mut q = s.state.lock();
                q.done = id;
                q.failed = failed;
                s.changed.notify_all();
                if failed {
                    return;
                }
            }
        })
        .ok()?;
        Some(Self {
            shared,
            worker: Some(worker),
        })
    }
    pub fn submit(&self, samples: Vec<i16>, asynchronous: bool) -> bool {
        let s = &self.shared;
        let mut q = s.state.lock();
        if q.failed || q.packets.len() >= 32 || q.samples + samples.len() > 1_600_000 {
            return false;
        }
        q.next += 1;
        let id = q.next;
        let epoch = q.epoch;
        q.samples += samples.len();
        q.packets.push_back((id, samples, !asynchronous));
        s.changed.notify_one();
        while !asynchronous && q.done < id && !q.failed && epoch == q.epoch {
            q = s.changed.wait(q)
        }
        !q.failed && epoch == q.epoch
    }
    pub fn stop(&self) {
        let mut q = self.shared.state.lock();
        q.epoch += 1;
        q.packets.clear();
        q.samples = 0;
        self.shared.changed.notify_all();
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        self.shared.state.lock().closed = true;
        self.shared.changed.notify_all();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
