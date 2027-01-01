//! The relay leaves no thread behind. This test counts the threads of its whole process, so it is the only
//! one in this file: a test beside it would start and end threads of its own while it counts.

use chilpa_chiltuipa_radio::PlayRelay;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

fn fixture(name: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()))
}

#[test]
fn stop_start_and_station_switch_leave_no_threads_behind() {
    fn thread_count() -> usize {
        std::fs::read_dir("/proc/self/task").map(|d| d.count()).unwrap_or(1)
    }

    let baseline = thread_count();
    let hev1 = fixture("tones_hev1.aac");
    let hev2 = fixture("lr_hev2.aac");

    for round in [hev1.as_slice(), hev2.as_slice(), hev1.as_slice()] {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let payload = round.to_vec();
        let srv = thread::spawn(move || {
            if let Ok((mut s, _)) = listener.accept() {
                let _ = s.set_nonblocking(false);
                let mut req = [0u8; 1024];
                let _ = s.read(&mut req);
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: audio/aacp\r\n\r\n");
                while !stop_bg.load(Ordering::Acquire) {
                    if s.write_all(&payload).is_err() {
                        break;
                    }
                    thread::sleep(Duration::from_millis(20));
                }
            }
        });

        let url = format!("http://127.0.0.1:{port}/live.aacp");
        let relay = PlayRelay::start(&url, &url, true).unwrap();
        let parsed = url::Url::parse(relay.local_url()).unwrap();
        let mut client = TcpStream::connect(("127.0.0.1", parsed.port().unwrap())).unwrap();
        client.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        client
            .write_all(format!("GET {} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n", parsed.path()).as_bytes())
            .unwrap();
        let mut buf = [0u8; 512];
        let n = client.read(&mut buf).unwrap();
        assert!(n > 0);
        drop(client);
        drop(relay);
        stop.store(true, Ordering::Release);
        srv.join().unwrap();
    }

    // Wait briefly for OS /proc/self/task cleanup after thread joins.
    let deadline = Instant::now() + Duration::from_secs(1);
    while thread_count() > baseline && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
    assert!(
        thread_count() <= baseline,
        "thread leak: baseline={baseline}, after={}",
        thread_count()
    );
}
