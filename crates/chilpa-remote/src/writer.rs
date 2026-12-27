//! One writer thread per client. The player's command loop only hands messages to a bounded
//! queue and never waits for a socket; the thread encodes them (framing from `frame`), writes
//! them, and builds a snapshot when one is wanted.
//!
//! - The caller updates its own state first and then sends the change, so a snapshot built after a
//!   dropped queue always holds what the dropped frames said.
//! - A snapshot is made by a function the caller gives, called **on the writer thread**, so the
//!   caller can build it from an immutable copy of its state (an `Arc`) without touching the
//!   command loop or the sound threads. It comes as an iterator of messages (`SnapshotBegin`,
//!   `QueueChunk`..., `SnapshotEnd`), so a 50 000-entry queue is never one big buffer.
//! - When the queue holds [`QUEUE_FRAMES`] entries and another arrives, the `Change`, `QueueChunk`
//!   and snapshot entries in it are dropped and one fresh snapshot is queued behind the rest
//!   ("a slow client never slows the player"). Answers (`Done`, `Page`, `CoverChunk`), `Refused`
//!   and `Shutdown` are kept, in order, because a snapshot does not carry them. If those alone
//!   leave no room for the snapshot, the client is failed (`send` returns `Closed`, the connection
//!   is shut down), so the memory bound holds. Changes with a `seq` not above the snapshot's are
//!   not written after it, so a window sees `seq` go up by one.
//! - A client that stops reading is cut off after the write timeout of one write. The timeout is
//!   per write, so a peer that takes one byte every few seconds keeps its thread (and nothing else:
//!   the queue stays bounded); the cap on clients is the host's, in `chilpa-tui-player`. One that
//!   disconnects, also in the middle of a snapshot, ends its thread at the next write. The thread
//!   shuts the connection down when it ends, but the descriptors stay open until the
//!   [`ClientWriter`] is dropped or finished, so a caller polls [`ClientWriter::is_closed`] and
//!   drops it.

use std::collections::VecDeque;
use std::io::{BufWriter, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::frame::write_frame;
use crate::message::Message;

/// Frames a client's queue holds before it is replaced by a snapshot.
pub const QUEUE_FRAMES: usize = 256;
/// How long one write may wait for a client that does not read.
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

/// Builds a snapshot. Called on the writer thread, once per snapshot.
pub type SnapshotFn = dyn Fn() -> Box<dyn Iterator<Item = Message> + Send> + Send + Sync;

/// The queue is closed: the client is gone, was cut off, or was failed because replies filled its queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Closed;

/// What [`ClientWriter::send`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Queued {
    /// The message waits its turn.
    Ok,
    /// The queue was full: it was dropped and a snapshot will come instead.
    Resync,
}

// The message is boxed: the largest one grew past the size clippy accepts next to `Snapshot`.
enum Item {
    Msg(Box<Message>),
    Snapshot,
}

struct Shared {
    queue: Mutex<State>,
    wake: Condvar,
    closed: AtomicBool,
    resyncs: AtomicU64,
    failed: AtomicBool,
    snapshots: AtomicU64,
}

struct State {
    items: VecDeque<Item>,
    finishing: bool,
}

/// The sending side of one connected client.
pub struct ClientWriter {
    shared: Arc<Shared>,
    stream: UnixStream,
    thread: Option<JoinHandle<()>>,
    capacity: usize,
}

impl ClientWriter {
    /// Starts the writer thread for `stream`. `snapshot` is called there whenever a snapshot is
    /// due. The write timeout is set on the stream.
    pub fn spawn(stream: UnixStream, snapshot: Arc<SnapshotFn>) -> std::io::Result<ClientWriter> {
        Self::with_limits(stream, snapshot, QUEUE_FRAMES, WRITE_TIMEOUT)
    }

    /// [`ClientWriter::spawn`] with a queue size and a write timeout of your own (tests).
    pub fn with_limits(
        stream: UnixStream,
        snapshot: Arc<SnapshotFn>,
        capacity: usize,
        write_timeout: Duration,
    ) -> std::io::Result<ClientWriter> {
        stream.set_write_timeout(Some(write_timeout))?;
        let out = stream.try_clone()?;
        let shared = Arc::new(Shared {
            queue: Mutex::new(State {
                items: VecDeque::new(),
                finishing: false,
            }),
            wake: Condvar::new(),
            closed: AtomicBool::new(false),
            resyncs: AtomicU64::new(0),
            failed: AtomicBool::new(false),
            snapshots: AtomicU64::new(0),
        });
        let sh = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("remote-writer".into())
            .spawn(move || run(&sh, out, &*snapshot))?;
        Ok(ClientWriter {
            shared,
            stream,
            thread: Some(thread),
            capacity: capacity.max(2),
        })
    }

    /// Queues one message. Never waits for the socket. When the queue is full it is dropped
    /// (this message with it) and a snapshot is queued instead.
    pub fn send(&self, msg: Message) -> Result<Queued, Closed> {
        self.push(Item::Msg(Box::new(msg)))
    }

    /// Queues a snapshot after what is queued now (the answer to `Subscribe`, after `Welcome`).
    pub fn request_snapshot(&self) -> Result<(), Closed> {
        self.push(Item::Snapshot).map(|_| ())
    }

    fn push(&self, item: Item) -> Result<Queued, Closed> {
        if self.shared.closed.load(Ordering::Acquire) {
            return Err(Closed);
        }
        let mut q = lock(&self.shared.queue);
        if q.finishing {
            return Err(Closed);
        }
        let full = q.items.len() >= self.capacity;
        let out = if full {
            // Only what a snapshot carries is dropped; answers and the end notice stay in order.
            q.items.retain(|i| !item_droppable(i));
            let reply = matches!(&item, Item::Msg(m) if !msg_droppable(m));
            if q.items.len() + 1 + usize::from(reply) > self.capacity {
                // Replies alone fill the queue: the memory bound holds by failing the client.
                q.finishing = true;
                self.shared.failed.store(true, Ordering::Release);
                drop(q);
                self.shared.closed.store(true, Ordering::Release);
                let _ = self.stream.shutdown(Shutdown::Both);
                self.shared.wake.notify_one();
                return Err(Closed);
            }
            if reply {
                q.items.push_back(item);
            }
            q.items.push_back(Item::Snapshot);
            self.shared.resyncs.fetch_add(1, Ordering::Relaxed);
            Queued::Resync
        } else {
            q.items.push_back(item);
            Queued::Ok
        };
        drop(q);
        self.shared.wake.notify_one();
        Ok(out)
    }

    /// Whether the thread has ended (the client left, was cut off or the stream failed).
    pub fn is_closed(&self) -> bool {
        self.shared.closed.load(Ordering::Acquire)
    }

    /// How many times a full queue was replaced by a snapshot.
    pub fn resyncs(&self) -> u64 {
        self.shared.resyncs.load(Ordering::Relaxed)
    }

    /// How many snapshots were written, whole or begun.
    pub fn snapshots(&self) -> u64 {
        self.shared.snapshots.load(Ordering::Relaxed)
    }

    /// Writes what is queued, then ends the thread and closes the connection, but in no case
    /// waits longer than `total` for all of it (the sum over every write, not one write). Returns
    /// whether everything queued was written. When the time is up the connection is shut down,
    /// so a write that waits fails at once, and the rest is dropped. It waits for the snapshot
    /// function the caller gave if one is running, so build snapshots from an immutable copy.
    /// Call it from a thread other than the command loop, or with a small `total` (the player
    /// host passes its own bound).
    pub fn finish_within(mut self, total: Duration) -> bool {
        lock(&self.shared.queue).finishing = true;
        self.shared.wake.notify_one();
        let until = Instant::now() + total;
        let mut clean = true;
        if let Some(t) = self.thread.take() {
            while !t.is_finished() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(2));
            }
            if !t.is_finished() {
                clean = false;
                self.shared.closed.store(true, Ordering::Release);
                let _ = self.stream.shutdown(Shutdown::Both);
                self.shared.wake.notify_one();
            }
            let _ = t.join();
        }
        let _ = self.stream.shutdown(Shutdown::Both);
        clean && !self.shared.failed.load(Ordering::Acquire)
    }
}

impl Drop for ClientWriter {
    /// Ends the thread without writing what is queued: the connection is shut down so a write
    /// that waits returns at once.
    fn drop(&mut self) {
        if let Some(t) = self.thread.take() {
            self.shared.closed.store(true, Ordering::Release);
            lock(&self.shared.queue).finishing = true;
            let _ = self.stream.shutdown(Shutdown::Both);
            self.shared.wake.notify_one();
            let _ = t.join();
        }
    }
}

fn lock(m: &Mutex<State>) -> MutexGuard<'_, State> {
    // A panic of the thread must not take the command loop with it.
    m.lock().unwrap_or_else(|p| p.into_inner())
}

fn run(sh: &Shared, stream: UnixStream, snapshot: &SnapshotFn) {
    let mut out = BufWriter::with_capacity(64 * 1024, stream);
    let mut floor = 0u64;
    // A panic of the caller's snapshot function must end this client, not leave it attached and silent.
    let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<(), ()> {
        loop {
            let item = {
                let mut q = lock(&sh.queue);
                loop {
                    if sh.closed.load(Ordering::Acquire) {
                        return Ok(());
                    }
                    if let Some(i) = q.items.pop_front() {
                        break i;
                    }
                    if q.finishing {
                        return out.flush().map_err(drop);
                    }
                    // Nothing queued: what is buffered goes out before waiting.
                    drop(q);
                    out.flush().map_err(drop)?;
                    q = lock(&sh.queue);
                    if q.items.is_empty() && !q.finishing && !sh.closed.load(Ordering::Acquire) {
                        q = sh.wake.wait(q).unwrap_or_else(|p| p.into_inner());
                    }
                    if let Some(i) = q.items.pop_front() {
                        break i;
                    }
                    if q.finishing {
                        drop(q);
                        return out.flush().map_err(drop);
                    }
                }
            };
            match item {
                Item::Msg(m) => {
                    let m = *m;
                    // A change the last snapshot already holds is not written again.
                    if matches!(&m, Message::Change { seq, .. } if *seq <= floor) {
                        continue;
                    }
                    write_frame(&mut out, &m).map_err(drop)?;
                }
                Item::Snapshot => {
                    sh.snapshots.fetch_add(1, Ordering::Relaxed);
                    for (n, m) in snapshot().enumerate() {
                        if n == 0 {
                            if let Message::SnapshotBegin { seq, .. } = &m {
                                floor = *seq;
                            }
                        }
                        if sh.closed.load(Ordering::Acquire) {
                            return Ok(());
                        }
                        write_frame(&mut out, &m).map_err(drop)?;
                    }
                    out.flush().map_err(drop)?;
                }
            }
        }
    }));
    if !matches!(ended, Ok(Ok(()))) {
        sh.failed.store(true, Ordering::Release);
    }
    sh.closed.store(true, Ordering::Release);
    let _ = out.get_ref().shutdown(Shutdown::Both);
}

/// What a resync may drop: the changes and snapshot pieces the next snapshot carries. Answers
/// to requests (`Done`, `Page`, `CoverChunk`), `Refused`, `Shutdown` and the like are not.
fn msg_droppable(m: &Message) -> bool {
    matches!(
        m,
        Message::Change { .. }
            | Message::QueueChunk { .. }
            | Message::SnapshotBegin { .. }
            | Message::SnapshotEnd
    )
}

fn item_droppable(i: &Item) -> bool {
    match i {
        Item::Snapshot => true,
        Item::Msg(m) => msg_droppable(m),
    }
}
