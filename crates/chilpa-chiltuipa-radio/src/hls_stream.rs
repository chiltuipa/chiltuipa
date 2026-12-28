//! Live HLS polling reader that feeds one continuous ADTS AAC or MP3 byte
//! stream to the loopback relay.
//!
//! Every playlist reload, variant hop, segment fetch, and HTTP redirect goes
//! through `net::follow_redirects` with the sticky `public` flag, bounded body
//! reads, per-request and per-list timeouts, and immediate abort on `stop`.

use crate::fmp4::{is_fmp4_box, Fmp4AudioDemuxer};
use crate::hls::{
    check_segments_allowed, parse_hls, HlsInit, HlsMedia, HlsPlaylist, HlsSegment,
    LIVE_START_SEGMENTS, MAX_HLS_PLAYLIST_BYTES, MAX_HLS_SEGMENTS, MAX_HLS_SEGMENT_BYTES,
    PLAYLIST_TIMEOUT, SEGMENT_TIMEOUT,
};
use crate::net::{self, RequestOptions};
use crate::ts::{AudioFormat, TsAudioDemuxer};
use crate::{inspect_response, status_error, RadioError, Result};
use std::collections::VecDeque;
use std::io::{self, Read};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use url::Url;

const MAX_SEEN_URIS: usize = MAX_HLS_SEGMENTS * 2;
const MAX_VARIANT_ATTEMPTS: usize = 4;
const STOP_SLEEP_SLICE: Duration = Duration::from_millis(50);
const MIN_POLL_INTERVAL: Duration = Duration::from_millis(200);
const MAX_POLL_INTERVAL: Duration = Duration::from_secs(10);
const MIN_IDLE_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_IDLE_TIMEOUT: Duration = Duration::from_secs(45);

/// Remembers which HLS segments have already been delivered so a reconnect
/// continues at the next segment instead of repeating the last three.
#[derive(Clone, Debug, Default)]
pub struct HlsCursor {
    seen_uris: VecDeque<String>,
    last_seq: Option<u64>,
    last_disc_seq: Option<u64>,
}

/// Fetches an HLS manifest (master or media) and, when given a master playlist,
/// follows the best playable variant URL to its media playlist. Every hop uses
/// `public` (sticky once false -> true) and respects `stop`.
pub(crate) fn fetch_media_playlist_with<F>(
    initial_url: &str,
    initial_body: &str,
    initial_private: bool,
    public: &mut bool,
    mut fetch_playlist: F,
) -> Result<(String, HlsMedia, bool)>
where
    F: FnMut(&str, &mut bool) -> Result<(String, String, bool)>,
{
    let base = Url::parse(initial_url).map_err(|_| RadioError::BadUrl)?;
    match parse_hls(initial_body, &base)? {
        HlsPlaylist::Media(media) => {
            let media_private = initial_private && !*public;
            check_segments_allowed(&media, !media_private)?;
            Ok((initial_url.to_string(), media, media_private))
        }
        HlsPlaylist::Master(master) => {
            let candidates = master.ranked_media_urls()?;
            let mut last_err = RadioError::UnsupportedFormat;
            for variant_url in candidates.into_iter().take(MAX_VARIANT_ATTEMPTS) {
                let mut variant_public = *public || !initial_private;
                match fetch_playlist(&variant_url, &mut variant_public) {
                    Ok((final_url, body, private)) => {
                        let vbase = Url::parse(&final_url).map_err(|_| RadioError::BadUrl)?;
                        match parse_hls(&body, &vbase) {
                            Ok(HlsPlaylist::Media(media)) => {
                                let media_private = private && !variant_public;
                                check_segments_allowed(&media, !media_private)?;
                                return Ok((final_url, media, media_private));
                            }
                            Ok(HlsPlaylist::Master(_)) => last_err = RadioError::UnsupportedFormat,
                            Err(err) => {
                                last_err = err;
                                if matches!(err, RadioError::Refused | RadioError::MixedAddress) {
                                    return Err(err);
                                }
                            }
                        }
                    }
                    Err(err) => {
                        last_err = err;
                        if matches!(err, RadioError::Refused | RadioError::MixedAddress) {
                            return Err(err);
                        }
                    }
                }
            }
            Err(last_err)
        }
    }
}

pub(crate) fn fetch_playlist_via<G>(
    url: &str,
    public: &mut bool,
    stop: Option<&Arc<AtomicBool>>,
    get: &mut G,
) -> Result<(String, String, bool)>
where
    G: FnMut(&str, &mut bool) -> Result<net::OpenResponse>,
{
    let reply = get(url, public)?;
    if !(200..300).contains(&reply.status) {
        return Err(status_error(reply.status));
    }
    inspect_response(&reply.headers)?;
    let private = reply.private;
    let bytes = net::read_bounded_body_stop(reply.body, MAX_HLS_PLAYLIST_BYTES, PLAYLIST_TIMEOUT, stop, RadioError::NotStation)?;
    Ok((reply.final_url, String::from_utf8_lossy(&bytes).into_owned(), private))
}

/// Fetches a playlist URL with hop checks, bounded size, and timeout.
/// Returns `(final_url, body, private)`.
pub(crate) fn fetch_playlist_http(
    url: &str,
    public: &mut bool,
    stop: Option<&Arc<AtomicBool>>,
    active_upstream: Option<&Arc<Mutex<Option<TcpStream>>>>,
) -> Result<(String, String, bool)> {
    let opts = RequestOptions {
        accept: "application/vnd.apple.mpegurl, audio/mpegurl, audio/x-mpegurl, */*",
        icy_metadata: false,
        body_read_timeout: Some(Duration::from_millis(250)),
        stop,
        active_socket: active_upstream,
    };
    let reply = net::follow_redirects(url, public, &opts)?;
    if !(200..300).contains(&reply.status) {
        return Err(status_error(reply.status));
    }
    inspect_response(&reply.headers)?;
    let private = reply.private;
    let bytes = net::read_bounded_body_stop(
        reply.body,
        MAX_HLS_PLAYLIST_BYTES,
        PLAYLIST_TIMEOUT,
        stop,
        RadioError::NotStation,
    )?;
    let body = String::from_utf8_lossy(&bytes).into_owned();
    Ok((reply.final_url, body, private))
}

/// Fetches a media segment with hop checks, bounded size, and timeout.
fn fetch_segment_http(
    url: &str,
    public: &mut bool,
    timeout: Duration,
    stop: Option<&Arc<AtomicBool>>,
    active_upstream: Option<&Arc<Mutex<Option<TcpStream>>>>,
) -> Result<Vec<u8>> {
    let opts = RequestOptions {
        accept: "*/*",
        icy_metadata: false,
        body_read_timeout: Some(Duration::from_millis(250)),
        stop,
        active_socket: active_upstream,
    };
    let reply = net::follow_redirects(url, public, &opts)?;
    if !(200..300).contains(&reply.status) {
        return Err(status_error(reply.status));
    }
    net::read_bounded_body_stop(reply.body, MAX_HLS_SEGMENT_BYTES, timeout, stop, RadioError::NotStation)
}

/// Continuous `Read` stream backed by a live or ended HLS media playlist.
pub(crate) struct HlsStream {
    playlist_url: String,
    public: bool,
    stop: Option<Arc<AtomicBool>>,
    active_upstream: Option<Arc<Mutex<Option<TcpStream>>>>,
    cursor: Option<Arc<Mutex<HlsCursor>>>,
    last_error: Option<Arc<Mutex<Option<RadioError>>>>,
    demuxer: TsAudioDemuxer,
    fmp4: Fmp4AudioDemuxer,
    cached_init: Option<HlsInit>,
    pending: VecDeque<HlsSegment>,
    seen_uris: VecDeque<String>,
    last_seq: Option<u64>,
    last_disc_seq: Option<u64>,
    has_media_sequence: bool,
    target_duration: Duration,
    poll_step: Duration,
    window_len: usize,
    end_list: bool,
    last_poll: Instant,
    next_poll_delay: Duration,
    last_progress: Instant,
    audio_buf: Vec<u8>,
    audio_pos: usize,
    uncommitted_seg: Option<(Option<u64>, u64, String)>,
    format: AudioFormat,
    has_format: bool,
    finished: bool,
}

impl HlsStream {
    /// Creates an `HlsStream` from an already-fetched media playlist and prefetches
    /// the first segment so the caller knows the audio `Content-Type` and catches
    /// encrypted, fMP4, unsupported, or refused segments before replying `200 OK`.
    #[cfg(test)]
    pub(crate) fn start(
        playlist_url: String,
        initial_media: HlsMedia,
        public: bool,
        stop: Option<Arc<AtomicBool>>,
        active_upstream: Option<Arc<Mutex<Option<TcpStream>>>>,
    ) -> Result<(HlsStream, AudioFormat)> {
        Self::start_with_state(playlist_url, initial_media, public, stop, active_upstream, None, None)
    }

    pub(crate) fn start_with_state(
        playlist_url: String,
        initial_media: HlsMedia,
        public: bool,
        stop: Option<Arc<AtomicBool>>,
        active_upstream: Option<Arc<Mutex<Option<TcpStream>>>>,
        cursor: Option<Arc<Mutex<HlsCursor>>>,
        last_error: Option<Arc<Mutex<Option<RadioError>>>>,
    ) -> Result<(HlsStream, AudioFormat)> {
        check_segments_allowed(&initial_media, public)?;
        let now = Instant::now();
        let target_duration = initial_media.target_duration;
        let (seen_uris, last_seq, last_disc_seq, resuming) = match cursor.as_ref().and_then(|c| c.lock().ok()) {
            Some(guard) if !guard.seen_uris.is_empty() || guard.last_seq.is_some() => (
                guard.seen_uris.clone(),
                guard.last_seq,
                guard.last_disc_seq,
                true,
            ),
            _ => (VecDeque::new(), None, None, false),
        };
        let mut stream = HlsStream {
            playlist_url,
            public,
            stop,
            active_upstream,
            cursor,
            last_error,
            demuxer: TsAudioDemuxer::new(),
            fmp4: Fmp4AudioDemuxer::new(),
            cached_init: None,
            pending: VecDeque::new(),
            seen_uris,
            last_seq,
            last_disc_seq,
            has_media_sequence: initial_media.has_media_sequence,
            target_duration,
            poll_step: target_duration.min(MAX_POLL_INTERVAL),
            window_len: initial_media.segments.len(),
            end_list: initial_media.end_list,
            last_poll: now,
            next_poll_delay: target_duration.min(MAX_POLL_INTERVAL),
            last_progress: now,
            audio_buf: Vec::new(),
            audio_pos: 0,
            uncommitted_seg: None,
            format: AudioFormat::Aac,
            has_format: false,
            finished: false,
        };
        stream.ingest_media(initial_media, !resuming, public);
        let format = stream.load_next_segment()?;
        stream.format = format;
        stream.has_format = true;
        Ok((stream, format))
    }

    fn stopped(&self) -> bool {
        self.stop.as_ref().is_some_and(|s| s.load(Ordering::Acquire))
    }

    fn idle_timeout(&self) -> Duration {
        self.target_duration.saturating_mul(3).clamp(MIN_IDLE_TIMEOUT, MAX_IDLE_TIMEOUT)
    }

    fn record_error(&self, err: RadioError) {
        if let Some(slot) = &self.last_error {
            if let Ok(mut guard) = slot.lock() {
                *guard = Some(err);
            }
        }
    }

    fn commit_uncommitted(&mut self) {
        let Some((seq, disc_seq, url)) = self.uncommitted_seg.take() else { return };
        if let Some(cursor) = &self.cursor {
            if let Ok(mut guard) = cursor.lock() {
                if let Some(s) = seq {
                    guard.last_seq = Some(s);
                }
                guard.last_disc_seq = Some(disc_seq);
                if !guard.seen_uris.iter().any(|u| u == &url) {
                    if guard.seen_uris.len() >= MAX_SEEN_URIS {
                        guard.seen_uris.pop_front();
                    }
                    guard.seen_uris.push_back(url);
                }
            }
        }
    }

    fn remember_uri(&mut self, uri: &str) {
        if self.seen_uris.len() >= MAX_SEEN_URIS {
            self.seen_uris.pop_front();
        }
        self.seen_uris.push_back(uri.to_string());
    }

    fn was_seen(&self, uri: &str) -> bool {
        self.seen_uris.iter().any(|u| u == uri)
    }

    /// Selects new segments to queue from a freshly parsed media playlist.
    /// Returns the number of newly queued segments.
    pub(crate) fn ingest_media(&mut self, media: HlsMedia, initial: bool, list_public: bool) -> usize {
        self.target_duration = media.target_duration;
        self.end_list = media.end_list;
        self.has_media_sequence = media.has_media_sequence;
        self.window_len = media.segments.len();

        let last_dur = media.segments.last().map(|s| s.duration).unwrap_or(Duration::ZERO);
        let base_step = if last_dur > Duration::ZERO {
            last_dur.clamp(MIN_POLL_INTERVAL, media.target_duration)
        } else {
            media.target_duration
        };
        self.poll_step = base_step.min(MAX_POLL_INTERVAL);

        let prev_disc = self.last_disc_seq;
        let disc_jumped = prev_disc.is_some_and(|prev| media.discontinuity_sequence > prev);
        let first_seq = media.segments.first().map(|s| s.sequence);
        let last_seq_in_list = media.segments.last().map(|s| s.sequence);

        let window_jumped = if media.has_media_sequence {
            let seq_restarted = disc_jumped
                && first_seq == Some(0)
                && self.last_seq.is_some_and(|prev| prev > 0);
            seq_restarted
                || match (self.last_seq, first_seq, last_seq_in_list) {
                    (Some(prev), Some(first), Some(last)) => {
                        // List moved past our position, or sequence reset backwards.
                        first > prev.saturating_add(1) || last < prev
                    }
                    _ => false,
                }
        } else {
            !initial
                && !self.seen_uris.is_empty()
                && !media.segments.iter().any(|s| self.was_seen(&s.url))
        };

        let start_idx = if (initial || window_jumped) && !media.end_list {
            media.segments.len().saturating_sub(LIVE_START_SEGMENTS)
        } else if !media.has_media_sequence && !initial {
            // Without numbers the place in the list is the only order: what stands before the last one heard is old.
            media.segments.iter().rposition(|s| self.was_seen(&s.url)).map_or(0, |at| at + 1)
        } else {
            0
        };

        let mut added = 0;
        for mut seg in media.segments.into_iter().skip(start_idx) {
            seg.from_public = list_public;
            if media.has_media_sequence
                && !initial
                && !window_jumped
                && self.last_seq.is_some_and(|prev| seg.sequence <= prev)
            {
                continue;
            }
            if self.was_seen(&seg.url) {
                if media.has_media_sequence {
                    self.last_seq = Some(self.last_seq.map_or(seg.sequence, |prev| prev.max(seg.sequence)));
                }
                continue;
            }
            if self.pending.len() >= MAX_HLS_SEGMENTS {
                break;
            }
            if added == 0
                && !initial
                && (window_jumped || prev_disc.is_some_and(|prev| seg.discontinuity_seq > prev))
            {
                seg.discontinuity = true;
            }
            if media.has_media_sequence {
                self.last_seq = Some(seg.sequence);
            }
            self.last_disc_seq = Some(seg.discontinuity_seq);
            self.remember_uri(&seg.url);
            self.pending.push_back(seg);
            added += 1;
        }
        if added == 0 && !initial {
            self.last_disc_seq = Some(
                self.last_disc_seq
                    .map_or(media.discontinuity_sequence, |prev| prev.max(media.discontinuity_sequence)),
            );
        }
        self.next_poll_delay = if self.window_len <= 1 || added == 0 {
            (self.poll_step / 2).max(MIN_POLL_INTERVAL)
        } else {
            self.poll_step
        };
        added
    }

    fn sleep_until_poll(&self) -> bool {
        let target = self.last_poll + self.next_poll_delay;
        while Instant::now() < target {
            if self.stopped() {
                return false;
            }
            let left = target.saturating_duration_since(Instant::now());
            thread::sleep(left.min(STOP_SLEEP_SLICE));
        }
        !self.stopped()
    }

    fn reload_playlist(&mut self) -> Result<usize> {
        let (final_url, body, list_private) = fetch_playlist_http(
            &self.playlist_url,
            &mut self.public,
            self.stop.as_ref(),
            self.active_upstream.as_ref(),
        )?;
        let list_public = self.public || !list_private;
        let base = Url::parse(&final_url).map_err(|_| RadioError::BadUrl)?;
        let media = match parse_hls(&body, &base)? {
            HlsPlaylist::Media(media) => media,
            HlsPlaylist::Master(_) => return Err(RadioError::UnsupportedFormat),
        };
        check_segments_allowed(&media, list_public)?;
        let added = self.ingest_media(media, false, list_public);
        self.last_poll = Instant::now();
        Ok(added)
    }

    /// Whether a station that is being heard goes on after this fault: one missing or unreadable segment, one list that
    /// did not come. Before the first sound every fault is said at once; a refused address and a stream that this
    /// program cannot play stay final.
    fn goes_on_after(&self, err: RadioError) -> bool {
        self.has_format
            && !matches!(
                err,
                RadioError::Refused | RadioError::MixedAddress | RadioError::HlsEncrypted | RadioError::HlsFmp4 | RadioError::BadUrl | RadioError::BadScheme | RadioError::HasCredentials
            )
    }

    fn load_next_segment(&mut self) -> Result<AudioFormat> {
        loop {
            if self.stopped() {
                return Err(RadioError::Timeout);
            }
            if self.last_progress.elapsed() >= self.idle_timeout() {
                self.record_error(RadioError::Timeout);
                return Err(RadioError::Timeout);
            }
            if let Some(seg) = self.pending.pop_front() {
                if seg.discontinuity {
                    self.demuxer.reset();
                    self.fmp4.reset();
                    self.cached_init = None;
                }
                let seg_timeout = SEGMENT_TIMEOUT.max(self.target_duration).min(Duration::from_secs(15));
                let mut seg_public = self.public || seg.from_public;
                if let Some(init) = &seg.init {
                    if self.cached_init.as_ref() != Some(init) {
                        let mut init_public = seg_public;
                        let init_raw = match fetch_segment_http(
                            &init.url,
                            &mut init_public,
                            seg_timeout,
                            self.stop.as_ref(),
                            self.active_upstream.as_ref(),
                        ) {
                            Ok(raw) => raw,
                            Err(_) if self.stopped() => return Err(RadioError::Timeout),
                            Err(err) if !err.is_retryable() && self.goes_on_after(err) => {
                                self.demuxer.reset();
                                self.fmp4.reset();
                                self.cached_init = None;
                                continue;
                            }
                            Err(err) => {
                                self.record_error(err);
                                return Err(err);
                            }
                        };
                        let init_slice = match init.range {
                            Some((off, len)) => {
                                let start = usize::try_from(off).map_err(|_| RadioError::NotStation)?;
                                let span = usize::try_from(len).map_err(|_| RadioError::NotStation)?;
                                let end = start.checked_add(span).ok_or(RadioError::NotStation)?;
                                init_raw.get(start..end).ok_or(RadioError::HlsFmp4)?
                            }
                            None => &init_raw[..],
                        };
                        if let Err(err) = self.fmp4.load_init(init_slice) {
                            if self.goes_on_after(err) {
                                self.demuxer.reset();
                                self.fmp4.reset();
                                self.cached_init = None;
                                continue;
                            }
                            self.record_error(err);
                            return Err(err);
                        }
                        self.cached_init = Some(init.clone());
                    }
                }
                let raw = match fetch_segment_http(
                    &seg.url,
                    &mut seg_public,
                    seg_timeout,
                    self.stop.as_ref(),
                    self.active_upstream.as_ref(),
                ) {
                    Ok(raw) => raw,
                    Err(_) if self.stopped() => return Err(RadioError::Timeout),
                    // Gone for good: the next one. A server that is only busy, or no network, ends in a new connection,
                    // which asks for this same segment again.
                    Err(err) if !err.is_retryable() && self.goes_on_after(err) => {
                        self.demuxer.reset();
                        self.fmp4.reset();
                        self.cached_init = None;
                        continue;
                    }
                    Err(err) => {
                        self.record_error(err);
                        return Err(err);
                    }
                };
                let extracted = if seg.init.is_some() || is_fmp4_box(&raw) {
                    self.fmp4.extract_segment(&raw)
                } else {
                    self.demuxer.extract_segment(&raw)
                };
                let (fmt, audio) = match extracted {
                    Ok(pair) => pair,
                    Err(err) if self.goes_on_after(err) => {
                        self.demuxer.reset();
                        self.fmp4.reset();
                        self.cached_init = None;
                        continue;
                    }
                    Err(err) => {
                        self.record_error(err);
                        return Err(err);
                    }
                };
                if self.has_format && fmt != self.format {
                    self.finished = true;
                    return Err(RadioError::UnsupportedFormat);
                }
                if audio.is_empty() {
                    continue;
                }
                self.audio_buf = audio;
                self.audio_pos = 0;
                self.uncommitted_seg = Some((
                    self.has_media_sequence.then_some(seg.sequence),
                    seg.discontinuity_seq,
                    seg.url,
                ));
                self.last_progress = Instant::now();
                return Ok(fmt);
            }
            if self.end_list {
                self.finished = true;
                return Err(RadioError::NotStation);
            }
            if !self.sleep_until_poll() {
                return Err(RadioError::Timeout);
            }
            if let Err(err) = self.reload_playlist() {
                // Tried again until the idle limit at the top of this loop, which ends in a new connection.
                if !self.stopped() && (err.is_retryable() || self.goes_on_after(err)) {
                    self.last_poll = Instant::now();
                    self.next_poll_delay = (self.poll_step / 2).max(MIN_POLL_INTERVAL);
                    continue;
                }
                if !self.stopped() {
                    self.record_error(err);
                }
                return Err(err);
            }
        }
    }
}

impl Read for HlsStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() || self.finished {
            return Ok(0);
        }
        loop {
            if self.stopped() {
                return Ok(0);
            }
            if self.audio_pos < self.audio_buf.len() {
                self.commit_uncommitted();
                let avail = &self.audio_buf[self.audio_pos..];
                let n = avail.len().min(buf.len());
                buf[..n].copy_from_slice(&avail[..n]);
                self.audio_pos += n;
                if self.audio_pos >= self.audio_buf.len() {
                    self.audio_buf.clear();
                    self.audio_pos = 0;
                }
                return Ok(n);
            }
            match self.load_next_segment() {
                Ok(_) => continue,
                Err(_) if self.finished || self.stopped() => return Ok(0),
                Err(RadioError::Timeout) => return Err(io::Error::other("hls timeout")),
                Err(RadioError::Refused | RadioError::MixedAddress) => {
                    return Err(io::Error::new(io::ErrorKind::PermissionDenied, "hls refused"));
                }
                Err(_) => return Err(io::Error::new(io::ErrorKind::InvalidData, "hls stream error")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ts::tests::{build_ts_segment, sample_adts_frame};
    use crate::PROBE_TIMEOUT;

    fn test_stream() -> HlsStream {
        let now = Instant::now();
        HlsStream {
            playlist_url: "http://127.0.0.1:9/live.m3u8".into(),
            public: false,
            stop: None,
            active_upstream: None,
            cursor: None,
            last_error: None,
            demuxer: TsAudioDemuxer::new(),
            fmp4: Fmp4AudioDemuxer::new(),
            cached_init: None,
            pending: VecDeque::new(),
            seen_uris: VecDeque::new(),
            last_seq: None,
            last_disc_seq: None,
            has_media_sequence: true,
            target_duration: Duration::from_secs(1),
            poll_step: Duration::from_secs(1),
            window_len: 0,
            end_list: false,
            last_poll: now,
            next_poll_delay: Duration::from_secs(1),
            last_progress: now,
            audio_buf: Vec::new(),
            audio_pos: 0,
            uncommitted_seg: None,
            format: AudioFormat::Aac,
            has_format: false,
            finished: false,
        }
    }

    fn make_media(seq: u64, disc_seq: u64, names: &[&str], disc_at: Option<usize>, end_list: bool) -> HlsMedia {
        let mut cur_disc = disc_seq;
        let segments = names
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let disc = disc_at == Some(i);
                if disc {
                    cur_disc += 1;
                }
                HlsSegment {
                    sequence: seq + i as u64,
                    url: format!("http://127.0.0.1:9/{name}"),
                    init: None,
                    duration: Duration::from_secs(1),
                    discontinuity: disc,
                    discontinuity_seq: cur_disc,
                    from_public: false,
                }
            })
            .collect();
        HlsMedia {
            target_duration: Duration::from_secs(1),
            media_sequence: seq,
            has_media_sequence: true,
            discontinuity_sequence: disc_seq,
            end_list,
            segments,
        }
    }

    #[test]
    fn live_start_queues_last_three_and_never_duplicates_or_misses_moved_list() {
        let initial = make_media(10, 0, &["s10.ts", "s11.ts", "s12.ts", "s13.ts", "s14.ts"], None, false);
        let mut stream = test_stream();
        assert_eq!(stream.ingest_media(initial, true, false), 3);
        let queued: Vec<_> = stream.pending.iter().map(|s| s.sequence).collect();
        assert_eq!(queued, vec![12, 13, 14]);
        stream.pending.clear();

        // Reload with overlap: only s15 is queued.
        let reload1 = make_media(12, 0, &["s12.ts", "s13.ts", "s14.ts", "s15.ts"], None, false);
        assert_eq!(stream.ingest_media(reload1, false, false), 1);
        assert_eq!(stream.pending.pop_front().unwrap().sequence, 15);

        // Same list again: nothing queued.
        let reload2 = make_media(12, 0, &["s12.ts", "s13.ts", "s14.ts", "s15.ts"], None, false);
        assert_eq!(stream.ingest_media(reload2, false, false), 0);

        // List moved far ahead (gap 16..=19 missed): jumps cleanly to tail and marks discontinuity for demuxer reset.
        let jumped = make_media(20, 0, &["s20.ts", "s21.ts", "s22.ts", "s23.ts"], None, false);
        assert_eq!(stream.ingest_media(jumped, false, false), 3);
        assert!(stream.pending[0].discontinuity, "window jump must reset demuxer");
        let jumped_seqs: Vec<_> = stream.pending.iter().map(|s| s.sequence).collect();
        assert_eq!(jumped_seqs, vec![21, 22, 23]);
        stream.pending.clear();

        // Discontinuity sequence jump with restarted media sequence: queues new URIs.
        let reset = make_media(0, 1, &["r0.ts", "r1.ts"], Some(0), false);
        assert_eq!(stream.ingest_media(reset, false, false), 2);
        let reset_urls: Vec<_> = stream.pending.iter().map(|s| s.url.clone()).collect();
        assert_eq!(reset_urls, vec!["http://127.0.0.1:9/r0.ts", "http://127.0.0.1:9/r1.ts"]);
    }

    #[test]
    fn contiguous_discontinuity_sequence_bump_keeps_all_segments_and_resets_demuxer() {
        let mut stream = test_stream();
        let initial = make_media(10, 0, &["s10.ts", "s11.ts", "s12.ts"], None, false);
        assert_eq!(stream.ingest_media(initial, true, false), 3);
        stream.pending.clear();

        // Discontinuity rolled off right before s13: sequence is contiguous (13..=17), disc_seq bumped 0 -> 1.
        let after_disc = make_media(13, 1, &["s13.ts", "s14.ts", "s15.ts", "s16.ts", "s17.ts"], None, false);
        assert_eq!(stream.ingest_media(after_disc, false, false), 5);
        let seqs: Vec<_> = stream.pending.iter().map(|s| s.sequence).collect();
        assert_eq!(seqs, vec![13, 14, 15, 16, 17], "must not skip contiguous segments s13 and s14");
        assert!(stream.pending[0].discontinuity, "first post-discontinuity segment must reset demuxer");
        assert!(!stream.pending[1].discontinuity);
    }

    #[test]
    fn playlist_without_media_sequence_advances_and_static_70_segment_list_never_repeats() {
        // 1. Station that omits #EXT-X-MEDIA-SEQUENCE while sliding filenames.
        let base = Url::parse("https://radio.example/live.m3u8").unwrap();
        let p0 = "#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXTINF:1,\na.ts\n#EXTINF:1,\nb.ts\n#EXTINF:1,\nc.ts\n#EXTINF:1,\nd.ts\n";
        let p1 = "#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXTINF:1,\nb.ts\n#EXTINF:1,\nc.ts\n#EXTINF:1,\nd.ts\n#EXTINF:1,\ne.ts\n";
        let HlsPlaylist::Media(m0) = parse_hls(p0, &base).unwrap() else { panic!() };
        let HlsPlaylist::Media(m1) = parse_hls(p1, &base).unwrap() else { panic!() };
        let mut stream = test_stream();
        assert_eq!(stream.ingest_media(m0, true, true), 3);
        stream.pending.clear();
        assert_eq!(stream.ingest_media(m1, false, true), 1, "e.ts must be queued even without #EXT-X-MEDIA-SEQUENCE");
        assert_eq!(stream.pending[0].url, "https://radio.example/e.ts");
        stream.pending.clear();

        // 2. Hostile 70-segment static playlist (> old 64-URI cap) cycling sequence numbers must queue 0 duplicates.
        let mut stream2 = test_stream();
        let names: Vec<String> = (0..70).map(|i| format!("static_{i}.ts")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut m_all = make_media(0, 0, &refs, None, true);
        m_all.end_list = false;
        // Feed all 70 via initial end_list-like full ingest by advancing window.
        assert_eq!(stream2.ingest_media(make_media(0, 0, &refs, None, true), true, false), 70);
        stream2.pending.clear();
        stream2.end_list = false;
        // Hostile reload bumps media_sequence to 1000 with the exact same 70 URIs.
        m_all.media_sequence = 1000;
        for (i, seg) in m_all.segments.iter_mut().enumerate() {
            seg.sequence = 1000 + i as u64;
        }
        assert_eq!(stream2.ingest_media(m_all, false, false), 0, "recycled URIs must never be re-queued");
    }

    #[test]
    fn single_short_segment_live_station_polls_at_half_segment_duration_without_gaps() {
        use std::io::Write;
        use std::net::TcpListener;
        use std::sync::atomic::AtomicUsize;

        let frames: Vec<Vec<u8>> = (1..=4).map(|tag| build_ts_segment(0x0F, &sample_adts_frame(tag), false)).collect();
        let expected: Vec<u8> = (1..=4).flat_map(sample_adts_frame).collect();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let started = Instant::now();
        let stop_srv = Arc::new(AtomicBool::new(false));
        let stop_bg = stop_srv.clone();
        let polls = Arc::new(AtomicUsize::new(0));
        let polls_bg = polls.clone();
        let srv = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(6);
            while !stop_bg.load(Ordering::Acquire) && Instant::now() < deadline {
                let Ok((mut s, _)) = listener.accept() else {
                    thread::sleep(Duration::from_millis(5));
                    continue;
                };
                // On macOS an accepted connection takes over the listener's non-blocking mode.
                let _ = s.set_nonblocking(false);
                let _ = s.set_read_timeout(Some(Duration::from_secs(1)));
                let mut req = [0u8; 1024];
                let n = s.read(&mut req).unwrap_or(0);
                let head = String::from_utf8_lossy(&req[..n]);
                let path = head.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("/");
                // Single 0.4s segment in playlist at a time, even though TARGETDURATION is 6s!
                let step = ((started.elapsed().as_millis() / 400) as usize).min(3);
                let (ct, body): (&str, Vec<u8>) = match path {
                    "/live.m3u8" => {
                        polls_bg.fetch_add(1, Ordering::SeqCst);
                        let end = if step == 3 { "#EXT-X-ENDLIST\n" } else { "" };
                        let text = format!(
                            "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXT-X-MEDIA-SEQUENCE:{step}\n#EXTINF:0.4,\ns{step}.ts\n{end}"
                        );
                        ("application/vnd.apple.mpegurl", text.into_bytes())
                    }
                    "/s0.ts" => ("video/mp2t", frames[0].clone()),
                    "/s1.ts" => ("video/mp2t", frames[1].clone()),
                    "/s2.ts" => ("video/mp2t", frames[2].clone()),
                    "/s3.ts" => ("video/mp2t", frames[3].clone()),
                    _ => ("text/plain", Vec::new()),
                };
                let status = if body.is_empty() { "404 Not Found" } else { "200 OK" };
                let reply = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(reply.as_bytes());
                let _ = s.write_all(&body);
            }
        });

        let url = format!("http://127.0.0.1:{port}/live.m3u8");
        let mut public = false;
        let (final_url, body, private) = fetch_playlist_http(&url, &mut public, None, None).unwrap();
        let (media_url, media, _) = fetch_media_playlist_with(&final_url, &body, private, &mut public, |u, p| {
            fetch_playlist_http(u, p, None, None)
        })
        .unwrap();
        let t0 = Instant::now();
        let (mut stream, _) = HlsStream::start(media_url, media, false, None, None).unwrap();
        let mut got = Vec::new();
        stream.read_to_end(&mut got).unwrap();
        stop_srv.store(true, Ordering::Release);
        srv.join().unwrap();

        assert_eq!(got, expected, "single-short-segment station missed or duplicated a segment");
        assert!(t0.elapsed() < Duration::from_secs(3), "slept for TARGETDURATION instead of segment duration: {:?}", t0.elapsed());
    }

    #[test]
    fn local_playlist_redirecting_to_public_on_reload_cannot_fetch_private_segments() {
        use std::io::Write;
        use std::net::TcpListener;
        use std::sync::atomic::AtomicUsize;

        let secret = TcpListener::bind("127.0.0.1:0").unwrap();
        secret.set_nonblocking(true).unwrap();
        let secret_port = secret.local_addr().unwrap().port();
        let secret_hits = Arc::new(AtomicUsize::new(0));
        let secret_hits_bg = secret_hits.clone();
        let done = Arc::new(AtomicBool::new(false));
        let done_bg = done.clone();
        let secret_srv = thread::spawn(move || {
            while !done_bg.load(Ordering::Acquire) {
                if let Ok((mut s, _)) = secret.accept() {
                    secret_hits_bg.fetch_add(1, Ordering::SeqCst);
                    let _ = s.read(&mut [0u8; 128]);
                } else {
                    thread::sleep(Duration::from_millis(10));
                }
            }
        });

        let seg0 = build_ts_segment(0x0F, &sample_adts_frame(31), false);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let polls = Arc::new(AtomicUsize::new(0));
        let polls_bg = polls.clone();
        let done_srv = done.clone();
        let srv = thread::spawn(move || {
            while !done_srv.load(Ordering::Acquire) {
                let Ok((mut s, _)) = listener.accept() else {
                    thread::sleep(Duration::from_millis(10));
                    continue;
                };
                // On macOS an accepted connection takes over the listener's non-blocking mode.
                let _ = s.set_nonblocking(false);
                let mut req = [0u8; 1024];
                let n = s.read(&mut req).unwrap_or(0);
                let head = String::from_utf8_lossy(&req[..n]);
                let path = head.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("/");
                match path {
                    "/live.m3u8" => {
                        let p = polls_bg.fetch_add(1, Ordering::SeqCst);
                        if p == 0 {
                            let body = "#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:0\n#EXTINF:0.2,\ns0.ts\n";
                            let reply = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/vnd.apple.mpegurl\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                                body.len()
                            );
                            let _ = s.write_all(reply.as_bytes());
                        } else {
                            // Redirects local station to a public host (simulated by check_segments_allowed / list_public).
                            let body = format!(
                                "#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:1\n#EXTINF:0.2,\nhttp://127.0.0.1:{secret_port}/secret.ts\n"
                            );
                            let reply = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/vnd.apple.mpegurl\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                                body.len()
                            );
                            let _ = s.write_all(reply.as_bytes());
                        }
                    }
                    "/s0.ts" => {
                        let reply = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: video/mp2t\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            seg0.len()
                        );
                        let _ = s.write_all(reply.as_bytes());
                        let _ = s.write_all(&seg0);
                    }
                    _ => {}
                }
            }
        });

        let url = format!("http://127.0.0.1:{port}/live.m3u8");
        let mut public = false;
        let (final_url, body, private) = fetch_playlist_http(&url, &mut public, None, None).unwrap();
        let (media_url, media, _) = fetch_media_playlist_with(&final_url, &body, private, &mut public, |u, p| {
            fetch_playlist_http(u, p, None, None)
        })
        .unwrap();
        let (mut stream, _) = HlsStream::start(media_url, media, false, None, None).unwrap();
        let mut first_chunk = [0u8; 64];
        let n = stream.read(&mut first_chunk).unwrap();
        assert_eq!(&first_chunk[..n], sample_adts_frame(31).as_slice());

        // Simulate reload where hop 0 was local (stream.public stays false) but redirect landed on a public list (list_private = false).
        let evil_media_text = format!(
            "#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:1\n#EXTINF:0.2,\nhttp://127.0.0.1:{secret_port}/secret.ts\n"
        );
        let HlsPlaylist::Media(evil_media) = parse_hls(&evil_media_text, &Url::parse("https://cdn.example/live.m3u8").unwrap()).unwrap() else {
            panic!()
        };
        assert_eq!(check_segments_allowed(&evil_media, true), Err(RadioError::Refused));
        stream.ingest_media(evil_media, false, true);
        let err = stream.read(&mut first_chunk).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);

        done.store(true, Ordering::Release);
        srv.join().unwrap();
        secret_srv.join().unwrap();
        assert_eq!(secret_hits.load(Ordering::SeqCst), 0, "private target was contacted after public redirect");
    }

    #[test]
    fn empty_audio_segments_and_stalled_playlist_respect_idle_timeout() {
        let mut stream = test_stream();
        stream.target_duration = Duration::from_secs(1);
        stream.last_progress = Instant::now() - stream.idle_timeout() - Duration::from_millis(10);
        // Queue 100 segments in pending: idle_timeout must still fire before fetching any of them!
        let names: Vec<String> = (0..100).map(|i| format!("empty_{i}.ts")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        stream.ingest_media(make_media(0, 0, &refs, None, false), true, false);
        assert_eq!(stream.load_next_segment(), Err(RadioError::Timeout));
    }

    #[test]
    fn master_playlist_caps_variant_fallback_attempts() {
        let mut master = String::from("#EXTM3U\n");
        for i in 0..20 {
            let bw = 500_000 - i * 1000;
            master.push_str(&format!("#EXT-X-STREAM-INF:BANDWIDTH={bw},CODECS=\"mp4a.40.2\"\nv{i}.m3u8\n"));
        }
        let mut public = true;
        let mut tried = 0usize;
        let err = fetch_media_playlist_with("https://pub.example/master.m3u8", &master, false, &mut public, |_, _| {
            tried += 1;
            Err(RadioError::NotFound)
        })
        .unwrap_err();
        assert_eq!(err, RadioError::NotFound);
        assert_eq!(tried, MAX_VARIANT_ATTEMPTS, "must not probe all 20 broken variants");
    }

    #[test]
    fn master_playlist_refusal_stops_immediately_without_trying_other_variants() {
        let master = "\
#EXTM3U
#EXT-X-STREAM-INF:BANDWIDTH=192000,CODECS=\"mp4a.40.2\"
http://127.0.0.1:9/secret.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=64000,CODECS=\"mp4a.40.2\"
https://ok.example/low.m3u8
";
        let mut public = true;
        let mut tried = Vec::new();
        let err = fetch_media_playlist_with("https://pub.example/master.m3u8", master, false, &mut public, |url, _| {
            tried.push(url.to_string());
            Err(RadioError::Refused)
        })
        .unwrap_err();
        assert_eq!(err, RadioError::Refused);
        assert_eq!(tried, vec!["http://127.0.0.1:9/secret.m3u8"]);
    }

    #[test]
    fn growing_local_hls_server_streams_continuous_ts_audio_without_duplicates() {
        use std::io::Write;
        use std::net::TcpListener;
        use std::sync::atomic::AtomicUsize;

        let seg0 = build_ts_segment(0x0F, &sample_adts_frame(10), true);
        let seg1 = build_ts_segment(0x0F, &sample_adts_frame(11), true);
        let seg2 = build_ts_segment(0x0F, &sample_adts_frame(12), true);
        let seg3 = build_ts_segment(0x0F, &sample_adts_frame(13), true);
        let seg4 = build_ts_segment(0x0F, &sample_adts_frame(14), true);
        let expected = [
            sample_adts_frame(11),
            sample_adts_frame(12),
            sample_adts_frame(13),
            sample_adts_frame(14),
        ]
        .concat();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let list_polls = Arc::new(AtomicUsize::new(0));
        let stop_srv = Arc::new(AtomicBool::new(false));
        let polls_srv = list_polls.clone();
        let stop_flag = stop_srv.clone();
        let srv = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(10);
            while !stop_flag.load(Ordering::Acquire) && Instant::now() < deadline {
                let Ok((mut s, _)) = listener.accept() else {
                    thread::sleep(Duration::from_millis(10));
                    continue;
                };
                // On macOS an accepted connection takes over the listener's non-blocking mode.
                let _ = s.set_nonblocking(false);
                let _ = s.set_read_timeout(Some(Duration::from_secs(1)));
                let mut req = [0u8; 2048];
                let n = s.read(&mut req).unwrap_or(0);
                let head = String::from_utf8_lossy(&req[..n]);
                let path = head
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");
                let (ct, body): (&str, Vec<u8>) = match path {
                    "/live.m3u8" => {
                        let poll = polls_srv.fetch_add(1, Ordering::SeqCst);
                        let text = if poll == 0 {
                            "#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:0\n#EXTINF:1,\nseg0.ts\n#EXTINF:1,\nseg1.ts\n#EXTINF:1,\nseg2.ts\n#EXTINF:1,\nseg3.ts\n".to_string()
                        } else {
                            "#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:1\n#EXTINF:1,\nseg1.ts\n#EXTINF:1,\nseg2.ts\n#EXTINF:1,\nseg3.ts\n#EXTINF:1,\nseg4.ts\n#EXT-X-ENDLIST\n".to_string()
                        };
                        ("application/vnd.apple.mpegurl", text.into_bytes())
                    }
                    "/seg0.ts" => ("video/mp2t", seg0.clone()),
                    "/seg1.ts" => ("video/mp2t", seg1.clone()),
                    "/seg2.ts" => ("video/mp2t", seg2.clone()),
                    "/seg3.ts" => ("video/mp2t", seg3.clone()),
                    "/seg4.ts" => ("video/mp2t", seg4.clone()),
                    _ => ("text/plain", Vec::new()),
                };
                let status = if body.is_empty() { "404 Not Found" } else { "200 OK" };
                let reply = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(reply.as_bytes());
                let _ = s.write_all(&body);
            }
        });

        let url = format!("http://127.0.0.1:{port}/live.m3u8");
        let mut public = false;
        let (final_url, body, private) = fetch_playlist_http(&url, &mut public, None, None).unwrap();
        let (media_url, media, media_private) = fetch_media_playlist_with(&final_url, &body, private, &mut public, |u, p| {
            fetch_playlist_http(u, p, None, None)
        })
        .unwrap();
        assert!(media_private);
        let (mut stream, fmt) = HlsStream::start(media_url, media, public, None, None).unwrap();
        assert_eq!(fmt, AudioFormat::Aac);
        let mut got = Vec::new();
        stream.read_to_end(&mut got).unwrap();
        stop_srv.store(true, Ordering::Release);
        srv.join().unwrap();
        assert_eq!(got, expected);
        assert!(list_polls.load(Ordering::SeqCst) >= 2);
    }

    #[test]
    fn public_hls_list_cannot_lead_to_private_variant_segment_or_redirect() {
        use std::net::{SocketAddr, TcpListener};
        use std::sync::atomic::AtomicUsize;

        // Private loopback listener that must never be contacted by any public HLS hop.
        let secret = TcpListener::bind("127.0.0.1:0").unwrap();
        secret.set_nonblocking(true).unwrap();
        let secret_port = secret.local_addr().unwrap().port();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_bg = hits.clone();
        let done = Arc::new(AtomicBool::new(false));
        let done_bg = done.clone();
        let secret_srv = thread::spawn(move || {
            while !done_bg.load(Ordering::Acquire) {
                match secret.accept() {
                    Ok((mut s, _)) => {
                        hits_bg.fetch_add(1, Ordering::SeqCst);
                        let _ = s.read(&mut [0u8; 256]);
                    }
                    Err(_) => thread::sleep(Duration::from_millis(10)),
                }
            }
        });

        let private_url = format!("http://127.0.0.1:{secret_port}/secret.ts");
        let opts = RequestOptions {
            accept: "*/*",
            icy_metadata: false,
            body_read_timeout: Some(PROBE_TIMEOUT),
            stop: None,
            active_socket: None,
        };

        // 1. Public master playlist pointing to a private variant.
        let master = format!("#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=128000,CODECS=\"mp4a.40.2\"\n{private_url}\n");
        let mut public = true;
        let err = fetch_media_playlist_with("https://pub.example/master.m3u8", &master, false, &mut public, |u, p| {
            fetch_playlist_http(u, p, None, None)
        })
        .unwrap_err();
        assert_eq!(err, RadioError::Refused);

        // 2. Public media playlist whose segment points to a private address.
        let media_body = format!("#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXTINF:1,\n{private_url}\n");
        let HlsPlaylist::Media(media) = parse_hls(&media_body, &Url::parse("https://pub.example/live.m3u8").unwrap()).unwrap() else {
            panic!("expected media");
        };
        assert_eq!(
            HlsStream::start("https://pub.example/live.m3u8".into(), media, true, None, None).err(),
            Some(RadioError::Refused)
        );

        // 3. Public segment URL that redirects to a private address via 302 Location.
        let mut pub_redirect = true;
        let redir_err = net::follow_redirects_with(
            "https://cdn.example/seg0.ts",
            &mut pub_redirect,
            &opts,
            |_, port| Ok(vec![SocketAddr::from(([93, 184, 216, 34], port))]),
            |at, _, _| Ok(net::tests::made_up(at, Some(&private_url), "video/mp2t", "")),
        )
        .err();
        assert_eq!(redir_err, Some(RadioError::Refused));

        done.store(true, Ordering::Release);
        secret_srv.join().unwrap();
        assert_eq!(hits.load(Ordering::SeqCst), 0, "private host must never be contacted");
    }

    #[test]
    fn hls_stop_interrupts_poll_sleep_promptly() {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        let mut stream = test_stream();
        stream.stop = Some(stop);
        stream.last_seq = Some(0);
        stream.last_disc_seq = Some(0);
        stream.target_duration = Duration::from_secs(60);
        stream.next_poll_delay = Duration::from_secs(60);
        let t0 = Instant::now();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(60));
            stop_bg.store(true, Ordering::Release);
        });
        assert!(!stream.sleep_until_poll());
        assert!(t0.elapsed() < Duration::from_millis(500), "stop took {:?}", t0.elapsed());
    }

    /// A station on this computer: `answer` gives the status and the body for a path and how often it was asked for.
    fn station(answer: impl Fn(&str, usize) -> (u16, Vec<u8>) + Send + 'static) -> (String, Arc<AtomicBool>, thread::JoinHandle<()>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let done = Arc::new(AtomicBool::new(false));
        let ends = done.clone();
        let server = thread::spawn(move || {
            let mut asked = std::collections::HashMap::<String, usize>::new();
            while !ends.load(Ordering::Acquire) {
                let Ok((mut s, _)) = listener.accept() else {
                    thread::sleep(Duration::from_millis(5));
                    continue;
                };
                let _ = s.set_nonblocking(false);
                let _ = s.set_read_timeout(Some(Duration::from_secs(1)));
                let mut req = [0u8; 2048];
                let n = s.read(&mut req).unwrap_or(0);
                let path = String::from_utf8_lossy(&req[..n]).split_whitespace().nth(1).unwrap_or("/").to_string();
                let times = asked.entry(path.clone()).or_default();
                let (status, body) = answer(&path, *times);
                *times += 1;
                let _ = std::io::Write::write_all(&mut s, format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes());
                let _ = std::io::Write::write_all(&mut s, &body);
            }
        });
        (address, done, server)
    }

    fn piece(tag: u8) -> Vec<u8> {
        build_ts_segment(0x0F, &sample_adts_frame(tag), false)
    }

    fn list(first: u64, names: &[&str], end: bool) -> Vec<u8> {
        let mut text = format!("#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:{first}\n");
        names.iter().for_each(|n| text.push_str(&format!("#EXTINF:1,\n{n}\n")));
        if end {
            text.push_str("#EXT-X-ENDLIST\n");
        }
        text.into_bytes()
    }

    /// Everything heard from the list at `/live.m3u8` until it ends.
    fn heard(address: &str) -> Vec<u8> {
        let url = format!("{address}/live.m3u8");
        let (at, body, _) = fetch_playlist_http(&url, &mut false, None, None).unwrap();
        let HlsPlaylist::Media(media) = parse_hls(&body, &Url::parse(&at).unwrap()).unwrap() else { panic!("a media list") };
        let (mut stream, _) = HlsStream::start(url, media, false, None, None).unwrap();
        let mut all = Vec::new();
        stream.read_to_end(&mut all).unwrap();
        all
    }

    fn sound(tags: &[u8]) -> Vec<u8> {
        tags.iter().flat_map(|t| sample_adts_frame(*t)).collect()
    }

    #[test]
    fn a_missing_and_an_unreadable_piece_are_skipped_and_the_next_ones_are_heard() {
        let (address, done, server) = station(|path, _| match path {
            "/live.m3u8" => (200, list(0, &["s1.ts", "s2.ts", "s3.ts", "s4.ts", "s5.ts"], true)),
            "/s1.ts" => (200, piece(1)),
            "/s3.ts" => (200, piece(3)),
            "/s4.ts" => (200, b"<html>an error page, not sound</html>".repeat(20)),
            "/s5.ts" => (200, piece(5)),
            _ => (404, Vec::new()),
        });
        let all = heard(&address);
        done.store(true, Ordering::Release);
        server.join().unwrap();
        assert_eq!(all, sound(&[1, 3, 5]));
    }

    #[test]
    fn a_list_that_is_missing_or_empty_once_is_asked_for_again() {
        let (address, done, server) = station(|path, times| match (path, times) {
            ("/live.m3u8", 0) => (200, list(7, &["s1.ts"], false)),
            ("/live.m3u8", 1) => (404, Vec::new()),
            ("/live.m3u8", 2) => (200, b"#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:8\n".to_vec()),
            ("/live.m3u8", _) => (200, list(7, &["s1.ts", "s2.ts"], true)),
            ("/s1.ts", _) => (200, piece(1)),
            ("/s2.ts", _) => (200, piece(2)),
            _ => (404, Vec::new()),
        });
        let all = heard(&address);
        done.store(true, Ordering::Release);
        server.join().unwrap();
        assert_eq!(all, sound(&[1, 2]));
    }

    #[test]
    fn a_missing_first_piece_is_said_at_once() {
        let (address, done, server) = station(|_, _| (404, Vec::new()));
        let media = make_media(0, 0, &["s1.ts"], None, false);
        let media = HlsMedia { segments: media.segments.into_iter().map(|s| HlsSegment { url: format!("{address}/s1.ts"), ..s }).collect(), ..media };
        let started = Instant::now();
        assert!(HlsStream::start(format!("{address}/live.m3u8"), media, false, None, None).is_err());
        assert!(started.elapsed() < Duration::from_secs(3));
        done.store(true, Ordering::Release);
        server.join().unwrap();
    }

    #[test]
    fn a_list_with_hours_of_rewind_starts_at_its_last_three_and_goes_on_with_the_next() {
        let base = Url::parse("https://radio.example/live/list.m3u8").unwrap();
        let text = |first: u64| {
            let mut text = format!("#EXTM3U\n#EXT-X-TARGETDURATION:7\n#EXT-X-MEDIA-SEQUENCE:{first}\n");
            (first..first + 4575).for_each(|n| text.push_str(&format!("#EXTINF:6.4,\nmaster-96000-20261227T000000-a-long-name-as-they-have-it-{n:010}.ts?sd=10&rebase=on\n")));
            assert!(text.len() > 425_000);
            text
        };
        let read = |first| match parse_hls(&text(first), &base).unwrap() {
            HlsPlaylist::Media(media) => media,
            HlsPlaylist::Master(_) => panic!("a media list"),
        };
        let mut stream = test_stream();
        assert_eq!(stream.ingest_media(read(100), true, true), 3);
        assert_eq!(stream.pending.iter().map(|s| s.sequence).collect::<Vec<_>>(), [4672, 4673, 4674]);
        assert_eq!(stream.ingest_media(read(101), false, true), 1);
        assert_eq!(stream.pending.back().unwrap().sequence, 4675);
    }

    #[test]
    fn a_list_without_numbers_never_goes_back_to_what_stood_before_the_start() {
        let media = |names: &[&str]| HlsMedia { has_media_sequence: false, ..make_media(0, 0, names, None, false) };
        let mut stream = test_stream();
        assert_eq!(stream.ingest_media(media(&["a", "b", "c", "d", "e"]), true, false), 3);
        assert_eq!(stream.ingest_media(media(&["a", "b", "c", "d", "e", "f"]), false, false), 1);
        assert!(stream.pending.back().unwrap().url.ends_with("/f"));
    }
}
