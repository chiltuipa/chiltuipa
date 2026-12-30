//! The window's own thread for looks at the listener's folders and files.
//!
//! Why: a share that does not answer holds a read of the disk for as long as it likes. On the facade's query
//! thread that would hold up every page, although the pages come from the database alone.
//!
//! Invariants: one job after the other, so a folder that does not answer stops further looks and nothing else;
//! nobody waits for this thread, the end of the program neither.

use std::sync::mpsc::{channel, Sender};

type Job = Box<dyn FnOnce() + Send>;

/// Started with the first job; ends by itself once the window is gone.
#[derive(Default)]
pub struct DiskThread {
    jobs: Option<Sender<Job>>,
}

impl DiskThread {
    /// Does `job` after those given before it. False when there is no thread to do it.
    pub fn submit(&mut self, job: impl FnOnce() + Send + 'static) -> bool {
        let mut job: Job = Box::new(job);
        if let Some(jobs) = &self.jobs {
            match jobs.send(job) {
                Ok(()) => return true,
                // The thread is gone (a job panicked): a new one takes over.
                Err(back) => job = back.0,
            }
        }
        let (jobs, given) = channel::<Job>();
        let started = std::thread::Builder::new().name("chiltuipa-disk".into()).spawn(move || {
            for job in given {
                job();
            }
        });
        self.jobs = None;
        if started.is_err() || jobs.send(job).is_err() {
            return false;
        }
        self.jobs = Some(jobs);
        true
    }
}
