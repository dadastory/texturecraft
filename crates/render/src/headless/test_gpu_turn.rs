use std::sync::{Condvar, Mutex, PoisonError};
use std::thread::{self, ThreadId};

static OWNER: Mutex<Option<(ThreadId, usize)>> = Mutex::new(None);
static RELEASED: Condvar = Condvar::new();

/// Serializes GPU test devices to avoid overlapping device teardown and recording.
/// Allow nested acquisition by tests that need two devices.
pub struct TestGpuTurn(ThreadId);

impl TestGpuTurn {
    pub fn take() -> Self {
        let thread = thread::current().id();
        let owner = OWNER.lock().unwrap_or_else(PoisonError::into_inner);
        let mut owner = RELEASED.wait_while(owner, |owner| owner.is_some_and(|(id, _)| id != thread)).unwrap_or_else(PoisonError::into_inner);
        owner.get_or_insert((thread, 0)).1 += 1;
        Self(thread)
    }
}

impl Drop for TestGpuTurn {
    fn drop(&mut self) {
        let mut owner = OWNER.lock().unwrap_or_else(PoisonError::into_inner);
        let Some((_, count)) = owner.as_mut().filter(|(id, _)| *id == self.0) else { return };
        *count -= 1;
        if *count == 0 {
            *owner = None;
            RELEASED.notify_one();
        }
    }
}
