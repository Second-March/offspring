//! Bookkeeping for running encodes.
//!
//! Several jobs can be in flight at once: nothing stops a user from
//! right-clicking a second file while the first is still encoding. Each
//! job therefore carries its own cancel flag and its own claim on output
//! names. Both used to be process-wide, so pressing ✕ on one toast (or
//! merely starting another job, which reset the flag) reached into every
//! other encode.
//!
//! A job is identified by the label of the window that shows it. The
//! encoder doesn't need to know any of this: it runs on the job's thread
//! and asks `is_cancelled()`, which reads the flag bound to that thread.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

struct Running {
    owner: String,
    cancel: Arc<AtomicBool>,
}

/// Every job that has been registered and hasn't finished.
static RUNNING: Mutex<Vec<Running>> = Mutex::new(Vec::new());

/// Output paths handed to a running job but possibly not on disk yet.
/// See [`claim_output`].
static CLAIMED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

thread_local! {
    /// The job this thread is working for. Empty on every other thread.
    static CURRENT: RefCell<Option<Current>> = const { RefCell::new(None) };
}

struct Current {
    cancel: Arc<AtomicBool>,
    claimed: Vec<PathBuf>,
}

/// These locks only guard plain vectors, so a panic elsewhere can't have
/// left them half-updated; recover instead of poisoning every later job.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A registered job. Dropping it (including on unwind) removes the job
/// and releases the output names it claimed.
pub struct JobGuard {
    cancel: Arc<AtomicBool>,
}

/// Register a job owned by window `owner`. Call this BEFORE spawning the
/// worker thread, so there is no gap in which the app believes it is idle
/// and lets the process exit.
pub fn register(owner: &str) -> JobGuard {
    let cancel = Arc::new(AtomicBool::new(false));
    lock(&RUNNING).push(Running {
        owner: owner.to_string(),
        cancel: Arc::clone(&cancel),
    });
    JobGuard { cancel }
}

impl JobGuard {
    /// Bind this job to the calling thread, then run `body`.
    pub fn run<T>(self, body: impl FnOnce() -> T) -> T {
        CURRENT.with(|c| {
            *c.borrow_mut() = Some(Current {
                cancel: Arc::clone(&self.cancel),
                claimed: Vec::new(),
            });
        });
        body()
        // `self` drops here, after `body` has finished with the outputs.
    }
}

impl Drop for JobGuard {
    fn drop(&mut self) {
        let claimed = CURRENT
            .with(|c| c.borrow_mut().take())
            .map(|c| c.claimed)
            .unwrap_or_default();
        lock(&CLAIMED).retain(|p| !claimed.contains(p));
        lock(&RUNNING).retain(|r| !Arc::ptr_eq(&r.cancel, &self.cancel));
    }
}

/// Ask every job owned by window `owner` to stop.
pub fn cancel(owner: &str) {
    for job in lock(&RUNNING).iter().filter(|r| r.owner == owner) {
        job.cancel.store(true, Ordering::SeqCst);
    }
}

/// Has the job on this thread been cancelled? Always false on a thread
/// that isn't running one.
pub fn is_cancelled() -> bool {
    CURRENT.with(|c| {
        c.borrow()
            .as_ref()
            .is_some_and(|c| c.cancel.load(Ordering::SeqCst))
    })
}

/// How many jobs are still running.
pub fn active() -> usize {
    lock(&RUNNING).len()
}

/// Claim `path` as an output of the current job. False when the name is
/// taken: by a file on disk, or by another running job that hasn't
/// created its file yet.
///
/// The second case is why an `exists()` check isn't enough. A GIF spends
/// its whole palette pass without an output file, so running the same
/// preset twice on one clip had both encodes pick the same name and
/// write over each other.
pub fn claim_output(path: &Path) -> bool {
    let mut claimed = lock(&CLAIMED);
    if path.exists() || claimed.iter().any(|p| p == path) {
        return false;
    }
    CURRENT.with(|c| {
        if let Some(current) = c.borrow_mut().as_mut() {
            claimed.push(path.to_path_buf());
            current.claimed.push(path.to_path_buf());
        }
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelling_one_window_leaves_the_others_running() {
        let a = register("test-cancel-a");
        let b = register("test-cancel-b");
        cancel("test-cancel-a");
        assert!(std::thread::spawn(move || a.run(is_cancelled)).join().unwrap());
        assert!(!std::thread::spawn(move || b.run(is_cancelled)).join().unwrap());
        // A thread with no job is never cancelled.
        assert!(!is_cancelled());
    }

    #[test]
    fn a_finished_job_is_forgotten_and_releases_its_names() {
        let path = std::env::temp_dir().join("offspring-claim-test-does-not-exist.gif");
        let first = register("test-claim-1");
        let second = register("test-claim-2");
        let p = path.clone();
        std::thread::spawn(move || {
            first.run(|| {
                assert!(claim_output(&p));
                // Another job can't take the name while this one runs,
                // even though no file exists yet.
                let p2 = p.clone();
                std::thread::spawn(move || second.run(|| assert!(!claim_output(&p2))))
                    .join()
                    .unwrap();
            });
        })
        .join()
        .unwrap();
        assert!(!lock(&CLAIMED).contains(&path));
        assert!(!lock(&RUNNING).iter().any(|r| r.owner.starts_with("test-claim")));
    }
}
