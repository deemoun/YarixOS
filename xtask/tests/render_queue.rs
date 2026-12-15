//! Host equivalents for the runtime mutex and thread interfaces.
extern crate alloc;
extern crate self as yarixos_rt;
pub type Result<T> = std::io::Result<T>;
pub mod thread {
    pub use std::thread::JoinHandle;
    pub fn spawn<F: FnOnce() + Send + 'static>(f: F) -> std::io::Result<JoinHandle<()>> {
        std::thread::Builder::new().spawn(f)
    }
}
pub mod sync {
    use std::sync::MutexGuard;
    pub struct Mutex<T>(std::sync::Mutex<T>);
    impl<T> Mutex<T> {
        pub fn new(value: T) -> Self {
            Self(std::sync::Mutex::new(value))
        }
        pub fn lock(&self) -> MutexGuard<'_, T> {
            self.0.lock().unwrap()
        }
    }
    pub struct Condvar(std::sync::Condvar);
    impl Condvar {
        pub fn new() -> Self {
            Self(std::sync::Condvar::new())
        }
        pub fn notify_one(&self) {
            self.0.notify_one()
        }
        pub fn notify_all(&self) {
            self.0.notify_all()
        }
        pub fn wait<'a, T>(&self, g: MutexGuard<'a, T>) -> MutexGuard<'a, T> {
            self.0.wait(g).unwrap()
        }
    }
}
#[path = "../../libs/app/src/render_queue.rs"]
mod render_queue;

#[test]
fn single_frame_backpressure_and_completion() {
    let (send, receive) = std::sync::mpsc::channel();
    let mut q = render_queue::RenderQueue::new(move |i| {
        receive.recv().unwrap();
        i * 2
    })
    .unwrap();
    assert_eq!(q.collect(true), None);
    for i in 0..100 {
        q.submit(i).unwrap();
        assert_eq!(q.submit(i + 1), Err(i + 1));
        assert_eq!(q.collect(false), None);
        send.send(()).unwrap();
        assert_eq!(q.collect(true), Some(i * 2));
    }
    drop(q);
}
