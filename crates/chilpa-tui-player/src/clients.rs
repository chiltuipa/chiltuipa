//! The windows connected to the player: the list, the rate limit and the reader thread.
//!
//! Each client has one reader thread (it only reads frames and hands them to the command loop
//! through a bounded channel, so a client that floods slows nobody but itself) and, once it has
//! said `Hello` in a version that works, one [`ClientWriter`] thread. The command loop owns the
//! list and is the only one that changes it.

use std::collections::HashMap;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::SyncSender;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chilpa_remote::writer::{ClientWriter, Closed};
use chilpa_remote::{read_frame, Message};

/// How long a connection may stay silent before it says `Hello`.
pub const HELLO_TIMEOUT: Duration = Duration::from_secs(5);

/// Most connections that have not said `Hello` yet: a peer that connects and says nothing holds one of these
/// for [`HELLO_TIMEOUT`], and may not hold them all.
pub const MAX_PENDING: usize = 4;
/// A silent connection younger than this is not sent away for a new one (a window says `Hello` at once).
const PENDING_GRACE: Duration = Duration::from_secs(1);
/// Most bytes of read frames that wait for the command loop, all clients together. A reader that cannot
/// add its frame within `INBOX_WAIT` is cut off.
pub const INBOX_BYTES: usize = 8 * 1024 * 1024;
const INBOX_WAIT: Duration = Duration::from_secs(2);

/// The bytes of the frames that were read and not yet taken by the command loop. Counted before a frame
/// is queued, so that a full queue of big frames cannot be the whole memory of the player.
pub(crate) struct Inbox {
    used: AtomicUsize,
    cap: usize,
}

impl Inbox {
    pub fn new(cap: usize) -> Inbox {
        Inbox {
            used: AtomicUsize::new(0),
            cap,
        }
    }

    /// Takes room for `n` bytes, waiting up to `within` for the loop to free some. An empty inbox always has room for one frame.
    pub fn reserve(&self, n: usize, within: Duration) -> bool {
        let end = Instant::now() + within;
        loop {
            let used = self.used.load(Ordering::Acquire);
            if (used == 0 || used.saturating_add(n) <= self.cap)
                && self
                    .used
                    .compare_exchange(used, used + n, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok()
            {
                return true;
            }
            if Instant::now() >= end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    pub fn release(&self, n: usize) {
        self.used.fetch_sub(n, Ordering::AcqRel);
    }

    #[cfg(test)]
    pub fn used(&self) -> usize {
        self.used.load(Ordering::Acquire)
    }
}

/// Why a client's reader ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Gone {
    /// The client closed the connection.
    Closed,
    /// It sent something that is not a message, or something other than `Hello` first, or was
    /// silent too long before `Hello`.
    Rubbish,
}

/// What reaches the command loop.
pub(crate) enum Event {
    Accepted(UnixStream),
    /// The client, the message and the bytes it took (given back to the inbox when the loop takes it).
    Frame(u64, Box<Message>, usize),
    Gone(u64, Gone),
    Stop {
        save: bool,
    },
}

/// A token bucket: `per_second` commands a second, and a burst of as many. Whole numbers only
/// (thousandths of a token), so there is nothing to round.
#[derive(Clone, Copy, Debug)]
pub struct RateLimit {
    per_second: u64,
    milli_tokens: u64,
    last: Instant,
}

impl RateLimit {
    pub fn new(per_second: u32, now: Instant) -> RateLimit {
        let per_second = u64::from(per_second);
        RateLimit {
            per_second,
            milli_tokens: per_second * 1000,
            last: now,
        }
    }

    /// Whether one more command is allowed at `now`.
    pub fn allow(&mut self, now: Instant) -> bool {
        let ms =
            u64::try_from(now.saturating_duration_since(self.last).as_millis()).unwrap_or(u64::MAX);
        self.last = self.last.max(now);
        self.milli_tokens = self
            .milli_tokens
            .saturating_add(ms.saturating_mul(self.per_second))
            .min(self.per_second * 1000);
        if self.milli_tokens >= 1000 {
            self.milli_tokens -= 1000;
            true
        } else {
            false
        }
    }
}

/// Where a client is in its life.
pub(crate) enum Phase {
    /// Connected, `Hello` not answered yet.
    Pending,
    Welcomed {
        writer: ClientWriter,
        subscribed: bool,
    },
}

pub(crate) struct Client {
    pub phase: Phase,
    /// The loop's own handle on the connection, to close it.
    pub stream: UnixStream,
    pub limit: RateLimit,
    /// When it connected.
    pub since: Instant,
}

impl Client {
    /// Queues a message for a welcomed client. `Err` means it is gone.
    pub fn send(&self, msg: Message) -> Result<(), Closed> {
        match &self.phase {
            Phase::Welcomed { writer, .. } => writer.send(msg).map(|_| ()),
            Phase::Pending => Ok(()),
        }
    }

    pub fn subscribed(&self) -> bool {
        matches!(
            self.phase,
            Phase::Welcomed {
                subscribed: true,
                ..
            }
        )
    }
}

/// The connected clients, at most `max`.
pub(crate) struct Clients {
    map: HashMap<u64, Client>,
    next_id: u64,
    max: usize,
    inbox: Arc<Inbox>,
}

impl Clients {
    pub fn new(max: usize) -> Clients {
        Clients::sized(max, INBOX_BYTES)
    }

    /// With room for `inbox` bytes of frames waiting for the loop.
    pub fn sized(max: usize, inbox: usize) -> Clients {
        Clients {
            map: HashMap::new(),
            next_id: 1,
            max,
            inbox: Arc::new(Inbox::new(inbox)),
        }
    }

    /// The loop has taken a frame of `bytes` out of the queue.
    pub fn taken(&self, bytes: usize) {
        self.inbox.release(bytes);
    }

    #[cfg(test)]
    pub fn inbox_used(&self) -> usize {
        self.inbox.used()
    }

    /// Makes room for a connection that has not said `Hello`: true when there are fewer than [`MAX_PENDING`] of
    /// them, or when the one that has been silent longest (past [`PENDING_GRACE`]) was sent away.
    fn pending_room(&mut self) -> bool {
        let pending: Vec<(u64, Instant)> = self
            .map
            .iter()
            .filter(|(_, c)| matches!(c.phase, Phase::Pending))
            .map(|(id, c)| (*id, c.since))
            .collect();
        if pending.len() < MAX_PENDING {
            return true;
        }
        match pending.into_iter().min_by_key(|(_, since)| *since) {
            Some((id, since)) if since.elapsed() >= PENDING_GRACE => {
                self.remove(id);
                true
            }
            _ => false,
        }
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut Client> {
        self.map.get_mut(&id)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&u64, &Client)> {
        self.map.iter()
    }

    /// Takes a new connection in, or gives it back when the limit is reached. The reader thread
    /// is started; it ends by itself when the connection is closed.
    pub fn add(
        &mut self,
        stream: UnixStream,
        per_second: u32,
        hello_within: Duration,
        tx: SyncSender<Event>,
    ) -> Result<u64, UnixStream> {
        if self.map.len() >= self.max || !self.pending_room() {
            return Err(stream);
        }
        let Ok(read_half) = stream.try_clone() else {
            return Err(stream);
        };
        let id = self.next_id;
        self.next_id += 1;
        let inbox = Arc::clone(&self.inbox);
        let spawned = std::thread::Builder::new()
            .name("player-reader".into())
            .spawn(move || read_loop(id, read_half, hello_within, &tx, &inbox));
        if spawned.is_err() {
            return Err(stream);
        }
        self.map.insert(
            id,
            Client {
                phase: Phase::Pending,
                stream,
                limit: RateLimit::new(per_second, Instant::now()),
                since: Instant::now(),
            },
        );
        Ok(id)
    }

    /// Drops a client: its writer thread ends and the connection is shut.
    pub fn remove(&mut self, id: u64) {
        if let Some(c) = self.map.remove(&id) {
            let _ = c.stream.shutdown(std::net::Shutdown::Both);
        }
    }

    /// Takes every client out, for the end of the host.
    pub fn drain(&mut self) -> Vec<Client> {
        self.map.drain().map(|(_, c)| c).collect()
    }
}

/// Reads with one deadline for everything, so a peer that sends a byte now and then does not
/// hold a place for ever.
struct Until<'a> {
    stream: &'a UnixStream,
    /// `None`: no deadline (after `Hello`).
    by: Option<Instant>,
    /// After the first byte of a frame of a greeted peer: how long the rest may take.
    whole_within: Option<Duration>,
    /// How many bytes were read through it.
    bytes: usize,
}

impl std::io::Read for Until<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if let Some(by) = self.by {
            let left = by.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(std::io::ErrorKind::TimedOut.into());
            }
            self.stream.set_read_timeout(Some(left))?;
        }
        let n = (&mut &*self.stream).read(buf)?;
        // A greeted peer may be idle, but a frame it has begun must come whole within the same limit.
        if self.by.is_none() && self.bytes == 0 && n > 0 {
            self.by = self.whole_within.map(|d| Instant::now() + d);
        }
        self.bytes += n;
        Ok(n)
    }
}

/// Reads frames and passes them on. The first must be `Hello` (or `Shutdown`, which ends the player from any version) and come within [`HELLO_TIMEOUT`] (or the host's own limit).
fn read_loop(
    id: u64,
    stream: UnixStream,
    hello_within: Duration,
    tx: &SyncSender<Event>,
    inbox: &Inbox,
) {
    let by = Instant::now() + hello_within;
    let mut greeted = false;
    let end = loop {
        // The limit of the last frame's rest is taken off: an idle peer waits without one.
        if greeted {
            let _ = stream.set_read_timeout(None);
        }
        let mut source = Until {
            stream: &stream,
            by: if greeted { None } else { Some(by) },
            whole_within: greeted.then_some(hello_within),
            bytes: 0,
        };
        let read = read_frame(&mut source);
        let bytes = source.bytes;
        match read {
            Ok(Some(msg)) => {
                if !greeted {
                    if !matches!(msg, Message::Hello { .. } | Message::Shutdown { .. }) {
                        break Gone::Rubbish;
                    }
                    greeted = true;
                    let _ = stream.set_read_timeout(None);
                }
                // Counted before it is queued; a peer that fills the inbox and keeps on is cut off.
                if !inbox.reserve(bytes, INBOX_WAIT) {
                    break Gone::Rubbish;
                }
                if tx.send(Event::Frame(id, Box::new(msg), bytes)).is_err() {
                    inbox.release(bytes);
                    return;
                }
            }
            Ok(None) => break Gone::Closed,
            Err(_) => break Gone::Rubbish,
        }
    };
    let _ = tx.send(Event::Gone(id, end));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_limit_allows_a_burst_then_the_rate() {
        let t = Instant::now();
        let mut r = RateLimit::new(200, t);
        let burst = (0..400).filter(|_| r.allow(t)).count();
        assert_eq!(burst, 200);
        // 100 ms later 20 more tokens have come.
        let later = t + Duration::from_millis(100);
        assert_eq!((0..400).filter(|_| r.allow(later)).count(), 20);
        // A long pause does not store more than a burst.
        let much_later = t + Duration::from_secs(60);
        assert_eq!((0..400).filter(|_| r.allow(much_later)).count(), 200);
    }

    #[test]
    fn a_clock_that_goes_back_gives_nothing_new() {
        let t = Instant::now() + Duration::from_secs(10);
        let mut r = RateLimit::new(10, t);
        assert_eq!((0..20).filter(|_| r.allow(t)).count(), 10);
        assert!(!r.allow(t - Duration::from_secs(5)));
    }
}

#[cfg(test)]
mod inbox_tests {
    use super::*;
    use chilpa_remote::{write_frame, Cmd, CURRENT};
    use std::sync::mpsc::sync_channel;

    #[test]
    fn the_inbox_gives_room_up_to_its_bytes_and_one_frame_when_empty() {
        let inbox = Inbox::new(10);
        assert!(inbox.reserve(6, Duration::ZERO));
        assert!(
            !inbox.reserve(6, Duration::from_millis(20)),
            "past the cap, after waiting"
        );
        inbox.release(6);
        assert!(inbox.reserve(6, Duration::ZERO));
        inbox.release(6);
        assert!(
            inbox.reserve(50, Duration::ZERO),
            "an empty inbox takes one frame, however big"
        );
        assert_eq!(inbox.used(), 50);
    }

    #[test]
    fn frames_that_wait_for_a_loop_that_does_not_take_them_are_bound_by_bytes() {
        // A loop that takes nothing (the channel is never read) and a peer that sends 8 MiB of frames.
        let cap = 2 * 1024 * 1024;
        let mut clients = Clients::sized(4, cap);
        let (tx, _rx) = sync_channel(1024);
        let (mine, theirs) = UnixStream::pair().unwrap();
        clients
            .add(theirs, 200, Duration::from_secs(5), tx)
            .unwrap();
        let sender = std::thread::spawn(move || {
            let mut mine = mine;
            let _ = write_frame(
                &mut mine,
                &Message::Hello {
                    protocol: CURRENT,
                    build: "t".into(),
                    client: chilpa_remote::ClientKind::Window,
                },
            );
            let big = Message::Command {
                req: 1,
                cmd: Cmd::Enqueue {
                    tracks: (0..200)
                        .map(|i| format!("{i:04}{}", "x".repeat(4000)))
                        .collect(),
                    at: chilpa_remote::At::Later,
                },
            };
            for _ in 0..10 {
                if write_frame(&mut mine, &big).is_err() {
                    break;
                }
            }
        });
        std::thread::sleep(Duration::from_millis(1000));
        let used = clients.inbox_used();
        assert!(used > 0, "something was read");
        assert!(
            used <= cap + 1024 * 1024,
            "{used} bytes wait, the cap is {cap}"
        );
        drop(clients);
        let _ = sender.join();
    }
}
