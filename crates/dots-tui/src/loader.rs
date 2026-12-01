//! Background loading (design D4): a few std threads run backend queries off the UI thread;
//! results land in an in-memory cache keyed by argv, with the time they were fetched.

use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, SystemTime};

use dots_core::Report;

use crate::backend::Backend;

pub type Argv = Vec<String>;

/// One cached query result.
#[derive(Debug, Default, Clone)]
pub struct Entry {
    pub report: Option<Arc<Report>>,
    pub fetched: Option<SystemTime>,
    /// A query for it is queued or running.
    pub loading: bool,
    /// Should be fetched again the next time it is shown (after an action or `Ctrl-r`).
    pub stale: bool,
    /// The next fetch passes `--refresh` (`Ctrl-r`).
    pub force: bool,
}

#[derive(Debug, Default)]
pub struct Cache {
    entries: HashMap<Argv, Entry>,
}

impl Cache {
    pub fn get(&self, argv: &[String]) -> Option<&Entry> {
        self.entries.get(argv)
    }

    pub fn entry(&mut self, argv: &[String]) -> &mut Entry {
        self.entries.entry(argv.to_vec()).or_default()
    }

    pub fn store(&mut self, argv: Argv, report: Report, now: SystemTime) {
        let e = self.entries.entry(argv).or_default();
        e.report = Some(Arc::new(report));
        e.fetched = Some(now);
        e.loading = false;
    }

    /// Everything is fetched again when next shown; `force` also bypasses the CLI's caches.
    pub fn invalidate_all(&mut self, force: bool) {
        for e in self.entries.values_mut() {
            e.stale = true;
            e.force |= force;
        }
    }

    pub fn loading(&self) -> impl Iterator<Item = &Argv> {
        self.entries
            .iter()
            .filter(|(_, e)| e.loading)
            .map(|(a, _)| a)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Job {
    /// Fetch `run` and cache it under `key` (`run` may add `--refresh`).
    Query { key: Argv, run: Argv },
    /// Run a command that changes something.
    Action { argv: Argv },
}

#[derive(Debug)]
pub enum Msg {
    Loaded { key: Argv, report: Report },
    Acted { argv: Argv, report: Report },
}

/// Which column a speculative query is for: a newer one for the same slot replaces it while it
/// still waits, so scrolling through a long list does not queue a query per row.
pub type Slot = u8;

/// Which jobs go first: actions, then what the visible columns show, then the highlighted
/// row's details, then prefetching for panels not on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    Action,
    Visible,
    Detail,
    Prefetch,
}

#[derive(Default)]
struct Queue {
    jobs: VecDeque<(Option<Slot>, Rank, Job)>,
    /// Prefetch queries running now (at most half the workers).
    prefetching: usize,
    shutdown: bool,
}

pub struct Pool {
    shared: Arc<(Mutex<Queue>, Condvar)>,
    rx: Receiver<Msg>,
}

impl Pool {
    pub fn new(backend: Arc<dyn Backend>, threads: usize) -> Pool {
        let shared: Arc<(Mutex<Queue>, Condvar)> = Arc::default();
        let (tx, rx) = channel();
        let threads = threads.max(1);
        // Prefetching never takes every worker: what comes on screen always finds one free.
        let prefetchers = (threads / 2).max(1);
        for _ in 0..threads {
            let shared = shared.clone();
            let tx: Sender<Msg> = tx.clone();
            let backend = backend.clone();
            std::thread::Builder::new()
                .name("dots-tui-worker".into())
                .spawn(move || worker(&shared, &tx, backend.as_ref(), prefetchers))
                .expect("spawn a worker thread");
        }
        Pool { shared, rx }
    }

    /// Queue a job. Actions go first, then queries, then speculative (slotted) queries, then
    /// prefetching. Returns the keys of queued queries this one replaced (their entries are no
    /// longer loading).
    pub fn submit(&self, slot: Option<Slot>, job: Job) -> Vec<Argv> {
        self.enqueue(slot, job, true)
    }

    /// Queue another job for a slot without replacing the ones already waiting for it (a column
    /// that needs several queries).
    pub fn submit_also(&self, slot: Option<Slot>, job: Job) {
        self.enqueue(slot, job, false);
    }

    /// Queue a query for a panel that is not on screen: after everything else, and on at most
    /// half the workers at a time.
    pub fn prefetch(&self, job: Job) {
        let (lock, cv) = &*self.shared;
        let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
        insert(&mut q, None, Rank::Prefetch, job);
        cv.notify_one();
    }

    /// A query that still waits as a prefetch is on screen now: move it up with the visible
    /// ones.
    pub fn promote(&self, key: &[String]) {
        let (lock, _) = &*self.shared;
        let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
        let at = q.jobs.iter().position(|(_, r, j)| {
            *r == Rank::Prefetch && matches!(j, Job::Query { key: k, .. } if k == key)
        });
        if let Some((_, _, job)) = at.and_then(|i| q.jobs.remove(i)) {
            insert(&mut q, None, Rank::Visible, job);
        }
    }

    fn enqueue(&self, slot: Option<Slot>, job: Job, replace: bool) -> Vec<Argv> {
        let (lock, cv) = &*self.shared;
        let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut dropped = Vec::new();
        if let Some(s) = slot.filter(|_| replace) {
            q.jobs.retain(|(js, _, j)| {
                let replace = *js == Some(s);
                if replace && let Job::Query { key, .. } = j {
                    dropped.push(key.clone());
                }
                !replace
            });
        }
        let rank = match (&job, slot) {
            (Job::Action { .. }, _) => Rank::Action,
            (_, None) => Rank::Visible,
            (_, Some(_)) => Rank::Detail,
        };
        insert(&mut q, slot, rank, job);
        cv.notify_one();
        dropped
    }

    pub fn try_recv(&self) -> Option<Msg> {
        self.rx.try_recv().ok()
    }

    pub fn recv_timeout(&self, d: Duration) -> Option<Msg> {
        self.rx.recv_timeout(d).ok()
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        // Workers finish their current query and exit; nobody waits for them (quitting must not
        // wait for a slow provider).
        let (lock, cv) = &*self.shared;
        lock.lock().unwrap_or_else(|e| e.into_inner()).shutdown = true;
        cv.notify_all();
    }
}

/// After the jobs of the same or a higher rank, before the lower ones.
fn insert(q: &mut Queue, slot: Option<Slot>, rank: Rank, job: Job) {
    let pos = q
        .jobs
        .iter()
        .position(|(_, r, _)| *r > rank)
        .unwrap_or(q.jobs.len());
    q.jobs.insert(pos, (slot, rank, job));
}

fn worker(
    shared: &(Mutex<Queue>, Condvar),
    tx: &Sender<Msg>,
    backend: &dyn Backend,
    prefetchers: usize,
) {
    let (lock, cv) = shared;
    loop {
        let (rank, job) = {
            let mut q = lock.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if q.shutdown {
                    return;
                }
                let full = q.prefetching >= prefetchers;
                let next = q
                    .jobs
                    .iter()
                    .position(|(_, r, _)| *r != Rank::Prefetch || !full);
                if let Some((_, r, j)) = next.and_then(|i| q.jobs.remove(i)) {
                    if r == Rank::Prefetch {
                        q.prefetching += 1;
                    }
                    break (r, j);
                }
                q = cv.wait(q).unwrap_or_else(|e| e.into_inner());
            }
        };
        let msg = match job {
            Job::Query { key, run } => {
                let mut report = backend.run(&run);
                // A command that does not take `--refresh` yet answers with a usage error: ask
                // again without it rather than showing that error as the panel's content.
                if run != key && is_usage_error(&report) {
                    report = backend.run(&key);
                }
                Msg::Loaded { key, report }
            }
            Job::Action { argv } => {
                let report = backend.run(&argv);
                Msg::Acted { argv, report }
            }
        };
        if rank == Rank::Prefetch {
            lock.lock().unwrap_or_else(|e| e.into_inner()).prefetching -= 1;
            // A prefetch that waited for a free prefetcher may run now.
            cv.notify_all();
        }
        if tx.send(msg).is_err() {
            return;
        }
    }
}

fn is_usage_error(r: &Report) -> bool {
    r.errors.iter().any(|d| d.code == "usage-error")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::FakeBackend;

    fn v(words: &[&str]) -> Argv {
        words.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_newer_speculative_query_replaces_a_waiting_one() {
        // One worker, busy for a while with the first job: the next two wait in the queue.
        let fake = FakeBackend::new().delay_for(&["slow"], Duration::from_millis(300));
        let pool = Pool::new(Arc::new(fake), 1);
        pool.submit(
            None,
            Job::Query {
                key: v(&["slow"]),
                run: v(&["slow"]),
            },
        );
        std::thread::sleep(Duration::from_millis(50));
        assert!(
            pool.submit(
                Some(1),
                Job::Query {
                    key: v(&["a"]),
                    run: v(&["a"])
                }
            )
            .is_empty()
        );
        let dropped = pool.submit(
            Some(1),
            Job::Query {
                key: v(&["b"]),
                run: v(&["b"]),
            },
        );
        assert_eq!(dropped, vec![v(&["a"])]);
        let mut got = Vec::new();
        while got.len() < 2 {
            if let Some(Msg::Loaded { key, .. }) = pool.recv_timeout(Duration::from_secs(5)) {
                got.push(key);
            }
        }
        assert_eq!(got, vec![v(&["slow"]), v(&["b"])]);
    }

    #[test]
    fn refresh_falls_back_when_the_command_does_not_take_it() {
        let mut usage = Report::failure("status", dots_core::ExitCode::Usage, vec![]);
        usage.errors.push(dots_core::Diagnostic::from_code(
            "usage-error",
            &[("detail", "x"), ("help", "dots status --help")],
        ));
        let fake = FakeBackend::new()
            .with(&["status", "--refresh"], usage)
            .with_data(&["status"], serde_json::json!({"ok": 1}));
        let pool = Pool::new(Arc::new(fake), 1);
        pool.submit(
            None,
            Job::Query {
                key: v(&["status"]),
                run: v(&["status", "--refresh"]),
            },
        );
        match pool.recv_timeout(Duration::from_secs(5)) {
            Some(Msg::Loaded { key, report }) => {
                assert_eq!(key, v(&["status"]));
                assert_eq!(report.data["ok"], 1);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn prefetching_leaves_a_worker_for_what_is_on_screen() {
        let fake = FakeBackend::new()
            .with_delay(Duration::from_millis(200))
            .delay_for(&["home"], Duration::ZERO);
        let pool = Pool::new(Arc::new(fake), 2);
        for p in ["p1", "p2", "p3"] {
            pool.prefetch(Job::Query {
                key: v(&[p]),
                run: v(&[p]),
            });
        }
        std::thread::sleep(Duration::from_millis(30));
        pool.submit(
            None,
            Job::Query {
                key: v(&["home"]),
                run: v(&["home"]),
            },
        );
        // A queued prefetch that comes on screen moves up.
        pool.promote(&v(&["p3"]));
        let mut got = Vec::new();
        while got.len() < 4 {
            if let Some(Msg::Loaded { key, .. }) = pool.recv_timeout(Duration::from_secs(5)) {
                got.push(key);
            }
        }
        assert_eq!(got[0], v(&["home"]), "{got:?}");
        let pos = |k: &str| got.iter().position(|g| *g == v(&[k])).unwrap();
        assert!(pos("p3") < pos("p2"), "{got:?}");
    }
}
