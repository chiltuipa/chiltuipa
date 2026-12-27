//! Live HLS polling reader that feeds one continuous ADTS AAC or MP3 byte
//! stream to the loopback relay.
//!
//! Every playlist reload, variant hop, segment fetch, and HTTP redirect goes
//! through `net::follow_redirects` with the sticky `public` flag, bounded body
//! reads, per-request and per-list timeouts, and immediate abort on `stop`.

use crate::hls::{
    parse_hls, HlsMedia, HlsPlaylist, HlsSegment, LIVE_START_SEGMENTS, MAX_HLS_PLAYLIST_BYTES,
    MAX_HLS_SEGMENTS, MAX_HLS_SEGMENT_BYTES, PLAYLIST_TIMEOUT, SEGMENT_TIMEOUT,
};
use crate::net::{self, RequestOptions};
use crate::ts::{AudioFormat, TsAudioDemuxer};
use crate::{status_error, RadioError, Result, PROBE_TIMEOUT};
use std::collections::VecDeque;
use std::io::{self, Read};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use url::Url;

const MAX_SEEN_URIS: usize = 64;
const STOP_SLEEP_SLICE: Duration = Duration::from_millis(50);
const MIN_POLL_INTERVAL: Duration = Duration::from_millis(200);
const MIN_IDLE_TIMEOUT: Duration = Duration::from_secs(15);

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
        HlsPlaylist::Media(media) => Ok((initial_url.to_string(), media, initial_private)),
        HlsPlaylist::Master(master) => {
            let candidates = master.ranked_media_urls()?;
            let mut last_err = RadioError::UnsupportedFormat;
            for variant_url in candidates {
                let mut variant_public = *public || !initial_private;
                match fetch_playlist(&variant_url, &mut variant_public) {
                    Ok((final_url, body, private)) => {
                        let vbase = Url::parse(&final_url).map_err(|_| RadioError::BadUrl)?;
                        match parse_hls(&body, &vbase) {
                            Ok(HlsPlaylist::Media(media)) => {
                                let media_private = private && !variant_public;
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
        body_read_timeout: Some(PROBE_TIMEOUT.min(PLAYLIST_TIMEOUT)),
        stop,
        active_socket: active_upstream,
    };
    let reply = net::follow_redirects(url, public, &opts)?;
    if !(200..300).contains(&reply.status) {
        return Err(status_error(reply.status));
    }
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
        body_read_timeout: Some(Duration::from_millis(500).min(PROBE_TIMEOUT)),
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
    demuxer: TsAudioDemuxer,
    pending: VecDeque<HlsSegment>,
    seen_uris: VecDeque<String>,
    last_seq: Option<u64>,
    last_disc_seq: Option<u64>,
    target_duration: Duration,
    end_list: bool,
    last_poll: Instant,
    next_poll_delay: Duration,
    last_progress: Instant,
    audio_buf: Vec<u8>,
    audio_pos: usize,
    format: AudioFormat,
    finished: bool,
}

impl HlsStream {
    /// Creates an `HlsStream` from an already-fetched media playlist and prefetches
    /// the first segment so the caller knows the audio `Content-Type` and catches
    /// encrypted, fMP4, unsupported, or refused segments before replying `200 OK`.
    pub(crate) fn start(
        playlist_url: String,
        initial_media: HlsMedia,
        public: bool,
        stop: Option<Arc<AtomicBool>>,
        active_upstream: Option<Arc<Mutex<Option<TcpStream>>>>,
    ) -> Result<(HlsStream, AudioFormat)> {
        let now = Instant::now();
        let target_duration = initial_media.target_duration;
        let mut stream = HlsStream {
            playlist_url,
            public,
            stop,
            active_upstream,
            demuxer: TsAudioDemuxer::new(),
            pending: VecDeque::new(),
            seen_uris: VecDeque::new(),
            last_seq: None,
            last_disc_seq: None,
            target_duration,
            end_list: initial_media.end_list,
            last_poll: now,
            next_poll_delay: target_duration,
            last_progress: now,
            audio_buf: Vec::new(),
            audio_pos: 0,
            format: AudioFormat::Aac,
            finished: false,
        };
        stream.ingest_media(initial_media, true);
        let format = stream.load_next_segment()?;
        stream.format = format;
        Ok((stream, format))
    }

    fn stopped(&self) -> bool {
        self.stop.as_ref().is_some_and(|s| s.load(Ordering::Acquire))
    }

    fn idle_timeout(&self) -> Duration {
        MIN_IDLE_TIMEOUT.max(self.target_duration.saturating_mul(4))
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
    pub(crate) fn ingest_media(&mut self, media: HlsMedia, initial: bool) -> usize {
        self.target_duration = media.target_duration;
        self.end_list = media.end_list;

        let disc_jumped = self
            .last_disc_seq
            .is_some_and(|prev| media.discontinuity_sequence > prev);
        let first_seq = media.segments.first().map(|s| s.sequence);
        let last_seq_in_list = media.segments.last().map(|s| s.sequence);

        let window_jumped = match (self.last_seq, first_seq, last_seq_in_list) {
            (Some(prev), Some(first), Some(last)) => {
                // List moved past our position, or sequence reset backwards.
                first > prev.saturating_add(1) || last < prev
            }
            _ => false,
        };
        let need_resync = initial || disc_jumped || window_jumped;

        let start_idx = if initial && !media.end_list {
            media.segments.len().saturating_sub(LIVE_START_SEGMENTS)
        } else if need_resync && !media.end_list {
            // Reset demuxer immediately only when we actually jumped over segments
            // or the sequence restarted; normal inline discontinuities reset on pop.
            if window_jumped {
                self.demuxer.reset();
            }
            media.segments.len().saturating_sub(LIVE_START_SEGMENTS)
        } else {
            0
        };

        let mut added = 0;
        for seg in media.segments.into_iter().skip(start_idx) {
            if !initial && !need_resync && self.last_seq.is_some_and(|prev| seg.sequence <= prev) {
                continue;
            }
            if self.was_seen(&seg.url) {
                self.last_seq = Some(self.last_seq.map_or(seg.sequence, |prev| prev.max(seg.sequence)));
                continue;
            }
            if self.pending.len() >= MAX_HLS_SEGMENTS {
                break;
            }
            self.last_seq = Some(seg.sequence);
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
        let (final_url, body, _) = fetch_playlist_http(
            &self.playlist_url,
            &mut self.public,
            self.stop.as_ref(),
            self.active_upstream.as_ref(),
        )?;
        let base = Url::parse(&final_url).map_err(|_| RadioError::BadUrl)?;
        let media = match parse_hls(&body, &base)? {
            HlsPlaylist::Media(media) => media,
            HlsPlaylist::Master(_) => return Err(RadioError::UnsupportedFormat),
        };
        let added = self.ingest_media(media, false);
        self.last_poll = Instant::now();
        self.next_poll_delay = if added > 0 {
            self.target_duration
        } else {
            (self.target_duration / 2).max(MIN_POLL_INTERVAL)
        };
        Ok(added)
    }

    fn load_next_segment(&mut self) -> Result<AudioFormat> {
        loop {
            if self.stopped() {
                return Err(RadioError::Timeout);
            }
            if let Some(seg) = self.pending.pop_front() {
                if seg.discontinuity {
                    self.demuxer.reset();
                }
                let seg_timeout = SEGMENT_TIMEOUT.max(self.target_duration).min(Duration::from_secs(15));
                let raw = fetch_segment_http(
                    &seg.url,
                    &mut self.public,
                    seg_timeout,
                    self.stop.as_ref(),
                    self.active_upstream.as_ref(),
                )?;
                let (fmt, audio) = self.demuxer.extract_segment(&raw)?;
                if audio.is_empty() {
                    continue;
                }
                self.audio_buf = audio;
                self.audio_pos = 0;
                self.last_progress = Instant::now();
                return Ok(fmt);
            }
            if self.end_list {
                self.finished = true;
                return Err(RadioError::NotStation);
            }
            if self.last_progress.elapsed() >= self.idle_timeout() {
                return Err(RadioError::Timeout);
            }
            if !self.sleep_until_poll() {
                return Err(RadioError::Timeout);
            }
            let _ = self.reload_playlist()?;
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
                Err(RadioError::Timeout) => return Err(io::Error::new(io::ErrorKind::TimedOut, "hls timeout")),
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
                    duration: Duration::from_secs(1),
                    discontinuity: disc,
                    discontinuity_seq: cur_disc,
                }
            })
            .collect();
        HlsMedia {
            target_duration: Duration::from_secs(1),
            media_sequence: seq,
            discontinuity_sequence: disc_seq,
            end_list,
            segments,
        }
    }

    #[test]
    fn live_start_queues_last_three_and_never_duplicates_or_misses_moved_list() {
        let initial = make_media(10, 0, &["s10.ts", "s11.ts", "s12.ts", "s13.ts", "s14.ts"], None, false);
        let mut stream = HlsStream {
            playlist_url: "http://127.0.0.1:9/live.m3u8".into(),
            public: false,
            stop: None,
            active_upstream: None,
            demuxer: TsAudioDemuxer::new(),
            pending: VecDeque::new(),
            seen_uris: VecDeque::new(),
            last_seq: None,
            last_disc_seq: None,
            target_duration: Duration::from_secs(1),
            end_list: false,
            last_poll: Instant::now(),
            next_poll_delay: Duration::from_secs(1),
            last_progress: Instant::now(),
            audio_buf: Vec::new(),
            audio_pos: 0,
            format: AudioFormat::Aac,
            finished: false,
        };
        assert_eq!(stream.ingest_media(initial, true), 3);
        let queued: Vec<_> = stream.pending.iter().map(|s| s.sequence).collect();
        assert_eq!(queued, vec![12, 13, 14]);
        stream.pending.clear();

        // Reload with overlap: only s15 is queued.
        let reload1 = make_media(12, 0, &["s12.ts", "s13.ts", "s14.ts", "s15.ts"], None, false);
        assert_eq!(stream.ingest_media(reload1, false), 1);
        assert_eq!(stream.pending.pop_front().unwrap().sequence, 15);

        // Same list again: nothing queued.
        let reload2 = make_media(12, 0, &["s12.ts", "s13.ts", "s14.ts", "s15.ts"], None, false);
        assert_eq!(stream.ingest_media(reload2, false), 0);

        // List moved far ahead (gap 16..=19 missed): jumps cleanly to tail.
        let jumped = make_media(20, 0, &["s20.ts", "s21.ts", "s22.ts", "s23.ts"], None, false);
        assert_eq!(stream.ingest_media(jumped, false), 3);
        let jumped_seqs: Vec<_> = stream.pending.iter().map(|s| s.sequence).collect();
        assert_eq!(jumped_seqs, vec![21, 22, 23]);
        stream.pending.clear();

        // Discontinuity sequence jump with restarted media sequence: queues new URIs.
        let reset = make_media(0, 1, &["r0.ts", "r1.ts"], Some(0), false);
        assert_eq!(stream.ingest_media(reset, false), 2);
        let reset_urls: Vec<_> = stream.pending.iter().map(|s| s.url.clone()).collect();
        assert_eq!(reset_urls, vec!["http://127.0.0.1:9/r0.ts", "http://127.0.0.1:9/r1.ts"]);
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
        let stream = HlsStream {
            playlist_url: "http://127.0.0.1:9/live.m3u8".into(),
            public: false,
            stop: Some(stop),
            active_upstream: None,
            demuxer: TsAudioDemuxer::new(),
            pending: VecDeque::new(),
            seen_uris: VecDeque::new(),
            last_seq: Some(0),
            last_disc_seq: Some(0),
            target_duration: Duration::from_secs(60),
            end_list: false,
            last_poll: Instant::now(),
            next_poll_delay: Duration::from_secs(60),
            last_progress: Instant::now(),
            audio_buf: Vec::new(),
            audio_pos: 0,
            format: AudioFormat::Aac,
            finished: false,
        };
        let t0 = Instant::now();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(60));
            stop_bg.store(true, Ordering::Release);
        });
        assert!(!stream.sleep_until_poll());
        assert!(t0.elapsed() < Duration::from_millis(500), "stop took {:?}", t0.elapsed());
    }
}
