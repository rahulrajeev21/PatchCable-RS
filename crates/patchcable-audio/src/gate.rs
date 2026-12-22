//! Lets the main thread turn off an audio callback at once, even while the system is slow to stop the stream.

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::thread;

pub struct Gate<T> {
    open: AtomicBool,
    running: AtomicBool,
    value: UnsafeCell<T>,
}

// SAFETY: `running` lets only one thread at a time reach the value, so sharing the gate only moves the value
// between threads.
unsafe impl<T: Send> Sync for Gate<T> {}

impl<T> Gate<T> {
    pub fn new(value: T) -> Self {
        Self {
            open: AtomicBool::new(true),
            running: AtomicBool::new(false),
            value: UnsafeCell::new(value),
        }
    }

    pub fn is_open(&self) -> bool {
        self.open.load(SeqCst)
    }

    /// Runs `f` unless the gate is closed or another thread is inside. Never waits.
    pub fn run(&self, f: impl FnOnce(&mut T)) {
        if self.running.swap(true, SeqCst) {
            return;
        }
        if self.is_open() {
            // SAFETY: `running` was false and is now true, so no other thread is here.
            f(unsafe { &mut *self.value.get() });
        }
        self.running.store(false, SeqCst);
    }

    /// Closes the gate for good. Once this returns, nothing is running and nothing will run.
    pub fn close(&self) {
        self.open.store(false, SeqCst);
        while self.running.load(SeqCst) {
            thread::yield_now();
        }
    }
}
