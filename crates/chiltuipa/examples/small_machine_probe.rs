//! Probe used by `scripts/small-machine.sh` to prepare a 100,000-track profile
//! and measure the real release `chiltuipa` binary inside a resource-capped container.

#[cfg(not(target_os = "linux"))]
fn main() {}

#[cfg(target_os = "linux")]
#[path = "../tests/synth/mod.rs"]
mod synth;

#[cfg(target_os = "linux")]
mod linux {
    use super::synth;

    use std::fs::File;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::os::fd::{FromRawFd, OwnedFd};
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    pub fn main() {
        let mut args = std::env::args().skip(1);
        match args.next().as_deref() {
            Some("--prep") => {
                let dir = PathBuf::from(args.next().expect("--prep DIR"));
                let tracks: usize = args.next().and_then(|s| s.parse().ok()).unwrap_or(100_000);
                let port: u16 = args.next().and_then(|s| s.parse().ok()).unwrap_or(18453);
                prep(&dir, tracks, port);
            }
            Some("--run") => {
                let bin = PathBuf::from(args.next().expect("--run BIN PROFILE WORK"));
                let profile = PathBuf::from(args.next().expect("--run BIN PROFILE WORK"));
                let work = PathBuf::from(args.next().expect("--run BIN PROFILE WORK"));
                let port: u16 = args.next().and_then(|s| s.parse().ok()).unwrap_or(18453);
                let seconds: u64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(300);
                let label = args.next().unwrap_or_else(|| "container".to_string());
                run(&bin, &profile, &work, port, seconds, &label);
            }
            _ => {
                eprintln!("usage: small_machine_probe --prep DIR [TRACKS] [PORT] | --run BIN PROFILE WORK [PORT] [SECONDS] [LABEL]");
                std::process::exit(2);
            }
        }
    }

    fn set_env(dir: &Path) {
        for (k, f) in [("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"), ("XDG_CACHE_HOME", "cache"), ("XDG_STATE_HOME", "state"), ("XDG_RUNTIME_DIR", "runtime")] {
            let p = dir.join(f);
            std::fs::create_dir_all(&p).unwrap();
            if f == "runtime" {
                let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o700));
            }
            std::env::set_var(k, p);
        }
        std::env::set_var("HOME", dir);
        std::env::set_var("TMPDIR", dir);
        std::env::set_var("CHILPA_DEV", "1");
        std::env::set_var("CHILPA_CAPTURE_REALTIME", "1");
        std::env::set_var("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null");
    }

    fn json_ok(body: &str) -> String {
        format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body)
    }

    /// Pretend OpenSubsonic server on 127.0.0.1:port with 50 albums and 500 tracks.
    fn start_pretend_server(port: u16) -> Arc<AtomicBool> {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let listener = TcpListener::bind(("127.0.0.1", port)).unwrap_or_else(|e| panic!("bind 127.0.0.1:{port}: {e}"));
        let albums_json = {
            let mut arr = Vec::with_capacity(50);
            for a in 0..50 {
                arr.push(format!(r#"{{"id":"al{a}","name":"Server Record {a:02}","artist":"Server Band {a:02}","songCount":10,"duration":100}}"#));
            }
            format!(r#"{{"subsonic-response":{{"status":"ok","version":"1.16.1","albumList2":{{"album":[{}]}}}}}}"#, arr.join(","))
        };
        std::thread::spawn(move || {
            listener.set_nonblocking(true).ok();
            while !flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let albums = albums_json.clone();
                        std::thread::spawn(move || {
                            let mut reader = BufReader::new(stream.try_clone().unwrap());
                            let mut first = String::new();
                            let _ = reader.read_line(&mut first);
                            loop {
                                let mut line = String::new();
                                if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                                    break;
                                }
                            }
                            let path = first.split_whitespace().nth(1).unwrap_or("");
                            let endpoint = path.split("/rest/").nth(1).unwrap_or("").split(['.', '?']).next().unwrap_or("");
                            let reply = match endpoint {
                                "ping" => json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","type":"navidrome","serverVersion":"0.54.0"}}"#),
                                "getOpenSubsonicExtensions" => json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","openSubsonicExtensions":[]}}"#),
                                "getMusicFolders" => json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","musicFolders":{"musicFolder":[{"id":1,"name":"Music"}]}}}"#),
                                "getScanStatus" => json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","scanStatus":{"scanning":false,"count":500}}}"#),
                                "getAlbumList2" | "getAlbumList" => json_ok(&albums),
                                "getAlbum" => {
                                    let aid = path.split("id=").nth(1).and_then(|s| s.split('&').next()).unwrap_or("al0");
                                    let num: usize = aid.strip_prefix("al").and_then(|s| s.parse().ok()).unwrap_or(0);
                                    let mut songs = Vec::with_capacity(10);
                                    for t in 1..=10 {
                                        songs.push(format!(
                                            r#"{{"id":"tr{num}_{t}","title":"Server Song {num:02}-{t:02}","album":"Server Record {num:02}","artist":"Server Band {num:02}","albumId":"{aid}","duration":10,"track":{t},"suffix":"wav"}}"#
                                        ));
                                    }
                                    json_ok(&format!(
                                        r#"{{"subsonic-response":{{"status":"ok","version":"1.16.1","album":{{"id":"{aid}","name":"Server Record {num:02}","artist":"Server Band {num:02}","song":[{}]}}}}}}"#,
                                        songs.join(",")
                                    ))
                                }
                                "getPlaylists" => json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","playlists":{"playlist":[]}}}"#),
                                "getLicense" => json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1","license":{"valid":true}}}"#),
                                _ => json_ok(r#"{"subsonic-response":{"status":"ok","version":"1.16.1"}}"#),
                            };
                            let _ = stream.write_all(reply.as_bytes());
                        });
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(10)),
                    Err(_) => break,
                }
            }
        });
        stop
    }

    fn prep(dir: &Path, tracks: usize, port: u16) {
        let marker = dir.join(format!(".ready-{tracks}-{port}"));
        let music = dir.join("music");
        let profile = dir.join("profile");
        if marker.exists() && profile.join("data/chilpa/library.db").exists() {
            println!("small-machine: reusing prepared {tracks}-track profile at {}", dir.display());
            return;
        }
        let _ = std::fs::remove_dir_all(&profile);
        std::fs::create_dir_all(&profile).unwrap();
        set_env(&profile);
        std::fs::create_dir_all(profile.join("config/chiltuipa")).unwrap();
        std::fs::write(profile.join("config/chiltuipa/config"), "start = albums\nui.home.discover = off\n").unwrap();

        let made = synth::make(&music, synth::Spec { tracks, seed: 1, seconds: 0 });
        println!("small-machine: generated {} tracks ({} albums)", made.tracks, made.albums);

        let stop = if port > 0 { Some(start_pretend_server(port)) } else { None };
        let mut api = chiltuipa::services::new_facade();
        assert!(api.start_scan(&music), "{}", api.now_playing().error);
        while api.scan_status().running {
            api.poll();
            std::thread::sleep(Duration::from_millis(25));
        }
        let st = api.scan_status();
        assert!(st.error.is_empty(), "scan failed: {}", st.error);
        api.use_output("file:capture", false);
        api.clear_queue();

        if port > 0 {
            api.start_servers();
            api.setup_server("subsonic");
            api.setup_address(&format!("http://127.0.0.1:{port}"));
            let until = Instant::now() + Duration::from_secs(20);
            while api.server_setup().step != "signin" {
                api.poll();
                assert!(Instant::now() < until, "setup stuck at {}", api.server_setup().step);
                std::thread::sleep(Duration::from_millis(50));
            }
            api.setup_sign_in("user", "pass", false);
            while !matches!(api.server_setup().step.as_str(), "libraries" | "done") {
                api.poll();
                assert!(Instant::now() < until, "sign-in stuck at {}", api.server_setup().step);
                std::thread::sleep(Duration::from_millis(50));
            }
            if api.server_setup().step == "libraries" {
                let libs: Vec<String> = api.server_setup().choices.iter().map(|c| c.0.clone()).collect();
                assert!(api.setup_finish(&libs), "{}", api.server_setup().error);
            }
            let sync_until = Instant::now() + Duration::from_secs(60);
            while !api.servers().first().is_some_and(|s| !s.syncing && s.tracks >= 500) {
                api.poll();
                assert!(Instant::now() < sync_until, "server sync did not finish");
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        drop(api);
        chilpa_api::settle_preferences(Duration::from_secs(10));
        if let Some(s) = stop {
            s.store(true, Ordering::Relaxed);
        }
        // Reset synced_at so each container round runs a live server sync too when sqlite3 is present.
        let db = profile.join("data/chilpa/library.db");
        let _ = Command::new("sqlite3").arg(&db).arg("UPDATE servers SET synced_at = NULL;").output();
        std::fs::write(&marker, "ok\n").unwrap();
    }

    fn copy_dir(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).into_iter().flatten().flatten() {
            let target = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy_dir(&entry.path(), &target);
            } else {
                std::fs::copy(entry.path(), target).unwrap();
            }
        }
    }

    fn open_pty() -> (OwnedFd, OwnedFd) {
        // SAFETY: standard POSIX pty calls.
        unsafe {
            let master = libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY);
            assert!(master >= 0, "posix_openpt: {}", std::io::Error::last_os_error());
            assert_eq!(libc::grantpt(master), 0);
            assert_eq!(libc::unlockpt(master), 0);
            let named = libc::ptsname(master);
            assert!(!named.is_null());
            let slave = libc::open(named, libc::O_RDWR | libc::O_NOCTTY);
            assert!(slave >= 0);
            let size = libc::winsize { ws_row: 30, ws_col: 120, ws_xpixel: 0, ws_ypixel: 0 };
            assert_eq!(libc::ioctl(slave, libc::TIOCSWINSZ, &size), 0);
            let flags = libc::fcntl(master, libc::F_GETFL);
            assert!(flags >= 0);
            assert_eq!(libc::fcntl(master, libc::F_SETFL, flags | libc::O_NONBLOCK), 0);
            (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave))
        }
    }

    fn read_u64(path: &str) -> Option<u64> {
        std::fs::read_to_string(path).ok()?.trim().parse().ok()
    }

    fn oom_killed() -> bool {
        let text = std::fs::read_to_string("/sys/fs/cgroup/memory.events").unwrap_or_default();
        text.lines().any(|l| {
            let mut p = l.split_whitespace();
            matches!((p.next(), p.next().and_then(|v| v.parse::<u64>().ok())), (Some("oom_kill" | "oom_group_kill"), Some(n)) if n > 0)
        })
    }

    fn target_pid(pid: u32) -> u32 {
        let children = std::fs::read_to_string(format!("/proc/{pid}/task/{pid}/children")).unwrap_or_default();
        children
            .split_whitespace()
            .filter_map(|s| s.parse::<u32>().ok())
            .next()
            .unwrap_or(pid)
    }

    fn proc_threads(pid: u32) -> Option<u64> {
        let p = target_pid(pid);
        let text = std::fs::read_to_string(format!("/proc/{p}/status")).ok()?;
        text.lines().find_map(|l| l.strip_prefix("Threads:")?.split_whitespace().next()?.parse().ok())
    }

    fn proc_cpu_ticks(pid: u32) -> Option<u64> {
        let p = target_pid(pid);
        let text = std::fs::read_to_string(format!("/proc/{p}/stat")).ok()?;
        let after = &text[text.rfind(')')? + 2..];
        let f: Vec<&str> = after.split_whitespace().collect();
        Some(f.get(11)?.parse::<u64>().ok()? + f.get(12)?.parse::<u64>().ok()?)
    }

    fn clk_tck() -> f64 {
        // SAFETY: sysconf(_SC_CLK_TCK) has no preconditions.
        f64::from(unsafe { libc::sysconf(libc::_SC_CLK_TCK) } as i32).max(1.0)
    }

    fn cgroup_cpu_secs() -> Option<f64> {
        let text = std::fs::read_to_string("/sys/fs/cgroup/cpu.stat").ok()?;
        let usec = text.lines().find_map(|l| l.strip_prefix("usage_usec ")?.trim().parse::<u64>().ok())?;
        Some(usec as f64 / 1_000_000.0)
    }

    fn drain(master: &mut File, buf: &mut Vec<u8>) -> usize {
        let mut tmp = [0u8; 8192];
        let mut total = 0;
        loop {
            match master.read(&mut tmp) {
                Ok(0) => break,
                Ok(n) => {
                    buf.extend_from_slice(&tmp[..n]);
                    total += n;
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock || e.raw_os_error() == Some(libc::EIO) => break,
                Err(_) => break,
            }
        }
        total
    }

    fn child_alive(child: &mut Child) -> Option<bool> {
        match child.try_wait() {
            Ok(None) => Some(true),
            Ok(Some(_)) | Err(_) => Some(false),
        }
    }

    fn measure_key(master: &mut File, child: &mut Child, buf: &mut Vec<u8>, bytes: &[u8]) -> Option<f64> {
        drain(master, buf);
        let start = Instant::now();
        master.write_all(bytes).ok()?;
        master.flush().ok()?;
        let mut saw_output = false;
        let mut last_out = start;
        let deadline = start + Duration::from_secs(15);
        while Instant::now() < deadline {
            if child_alive(child) == Some(false) {
                return None;
            }
            if drain(master, buf) > 0 {
                saw_output = true;
                last_out = Instant::now();
            } else if saw_output && last_out.elapsed() >= Duration::from_millis(25) {
                return Some(last_out.duration_since(start).as_secs_f64() * 1000.0);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        saw_output.then(|| last_out.duration_since(start).as_secs_f64() * 1000.0)
    }

    fn run(bin: &Path, profile_tpl: &Path, work: &Path, port: u16, seconds: u64, label: &str) {
        let run_dir = work.join("run-profile");
        let _ = std::fs::remove_dir_all(&run_dir);
        copy_dir(profile_tpl, &run_dir);
        let log_path = work.join("chiltuipa.log");
        let _ = std::fs::remove_file(&log_path);

        let stop_srv = if port > 0 { Some(start_pretend_server(port)) } else { None };
        let (master_fd, slave_fd) = open_pty();
        let sin = slave_fd.try_clone().unwrap();
        let sout = slave_fd.try_clone().unwrap();
        let serr = slave_fd.try_clone().unwrap();
        drop(slave_fd);

        let mut cmd = Command::new(bin);
        cmd.args(["--output", "file:capture", "--log"])
            .arg(&log_path)
            .env("HOME", &run_dir)
            .env("XDG_CONFIG_HOME", run_dir.join("config"))
            .env("XDG_DATA_HOME", run_dir.join("data"))
            .env("XDG_CACHE_HOME", run_dir.join("cache"))
            .env("XDG_STATE_HOME", run_dir.join("state"))
            .env("XDG_RUNTIME_DIR", run_dir.join("runtime"))
            .env("TMPDIR", &run_dir)
            .env("TERM", "xterm-256color")
            .env("CHILPA_DEV", "1")
            .env("CHILPA_CAPTURE_REALTIME", "1")
            .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null")
            .stdin(Stdio::from(sin))
            .stdout(Stdio::from(sout))
            .stderr(Stdio::from(serr));
        // SAFETY: setsid and TIOCSCTTY run before exec on fd 0.
        unsafe {
            cmd.pre_exec(|| {
                if libc::setsid() < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::ioctl(0, libc::TIOCSCTTY, 0) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }

        let cpu_before = cgroup_cpu_secs().unwrap_or(0.0);
        let started = Instant::now();
        let mut child = cmd.spawn().expect("spawn chiltuipa");
        let pid = child.id();
        let mut master = File::from(master_fd);
        let mut out = Vec::new();
        let mut max_threads: u64 = 0;

        let mut first_screen_s: Option<f64> = None;
        let first_deadline = started + Duration::from_secs(seconds.clamp(60, 180));
        while Instant::now() < first_deadline {
            if let Some(t) = proc_threads(pid) {
                max_threads = max_threads.max(t);
            }
            drain(&mut master, &mut out);
            let tail = String::from_utf8_lossy(&out[out.len().saturating_sub(8192)..]);
            if tail.contains("Albums") && !tail.contains("Loading") && (tail.contains("19") || tail.contains("20") || tail.contains("Server Band")) {
                first_screen_s = Some(started.elapsed().as_secs_f64());
                break;
            }
            if child_alive(&mut child) == Some(false) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }

        let mut key_latencies = Vec::new();
        if first_screen_s.is_some() && child_alive(&mut child) == Some(true) {
            let keys: &[&[u8]] = &[
                b"j", b"j", b"j", b"\x1b[6~", b"\x1b[6~", b"\x1b[5~", b"\x1b[H",
                b"/", b"H", b"a", b"r", b"b", b"o", b"r", b"\r",
                b"\x1b", b"j", b"\r",
            ];
            for k in keys {
                if let Some(ms) = measure_key(&mut master, &mut child, &mut out, k) {
                    key_latencies.push(ms);
                }
                if let Some(t) = proc_threads(pid) {
                    max_threads = max_threads.max(t);
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            // Start playing the first song of the opened album and enable repeat all.
            let _ = master.write_all(b"r\r");
            let _ = master.flush();
        }

        // Measure CPU while playing for up to 15 s (staying within the configured duration).
        let mut play_cpu_pct: Option<f64> = None;
        if child_alive(&mut child) == Some(true) {
            let wait_play = Instant::now() + Duration::from_secs(10);
            while Instant::now() < wait_play && child_alive(&mut child) == Some(true) {
                drain(&mut master, &mut out);
                if String::from_utf8_lossy(&out[out.len().saturating_sub(4096)..]).contains("▶") {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            // Wait for startup server sync & hunt to settle briefly before measuring pure playing CPU.
            let play_window = Duration::from_secs(15.min(seconds.saturating_sub(started.elapsed().as_secs()).max(1)));
            if let Some(t0) = proc_cpu_ticks(pid) {
                let w0 = Instant::now();
                while w0.elapsed() < play_window && child_alive(&mut child) == Some(true) {
                    drain(&mut master, &mut out);
                    if let Some(t) = proc_threads(pid) {
                        max_threads = max_threads.max(t);
                    }
                    std::thread::sleep(Duration::from_millis(250));
                }
                if let Some(t1) = proc_cpu_ticks(pid) {
                    let dt = w0.elapsed().as_secs_f64();
                    if dt > 0.5 {
                        play_cpu_pct = Some((t1.saturating_sub(t0)) as f64 / clk_tck() / dt * 100.0);
                    }
                }
            }
        }

        // Stay active (periodic browsing + playing) until `seconds` (up to 5 minutes) to capture 5-minute CPU and peak memory.
        let total_window = Duration::from_secs(seconds);
        let mut step = 0usize;
        let mut proc_cpu_s = proc_cpu_ticks(pid).map(|t| t as f64 / clk_tck());
        while started.elapsed() < total_window && child_alive(&mut child) == Some(true) {
            drain(&mut master, &mut out);
            if let Some(t) = proc_threads(pid) {
                max_threads = max_threads.max(t);
            }
            if let Some(t) = proc_cpu_ticks(pid) {
                proc_cpu_s = Some(t as f64 / clk_tck());
            }
            if step.is_multiple_of(10) {
                let key = if step.is_multiple_of(20) { b"\x1b[6~" } else { b"\x1b[5~" };
                let _ = master.write_all(key);
            }
            step += 1;
            std::thread::sleep(Duration::from_millis(250));
        }
        // Re-measure steady playing CPU after 5 minutes of running if we ran >= 60s.
        if seconds >= 60 && child_alive(&mut child) == Some(true) {
            if let Some(t0) = proc_cpu_ticks(pid) {
                let w0 = Instant::now();
                while w0.elapsed() < Duration::from_secs(10) && child_alive(&mut child) == Some(true) {
                    drain(&mut master, &mut out);
                    std::thread::sleep(Duration::from_millis(250));
                }
                if let Some(t1) = proc_cpu_ticks(pid) {
                    let dt = w0.elapsed().as_secs_f64();
                    if dt > 0.5 {
                        play_cpu_pct = Some((t1.saturating_sub(t0)) as f64 / clk_tck() / dt * 100.0);
                    }
                    proc_cpu_s = Some(t1 as f64 / clk_tck());
                }
            }
        }

        if let Some(t) = proc_cpu_ticks(pid) {
            proc_cpu_s = Some(t as f64 / clk_tck());
        }
        let mut killed_oom = oom_killed();
        if child_alive(&mut child) == Some(true) {
            let _ = master.write_all(b"\x11");
            let quit_end = Instant::now() + Duration::from_secs(5);
            while Instant::now() < quit_end && child_alive(&mut child) == Some(true) {
                drain(&mut master, &mut out);
                std::thread::sleep(Duration::from_millis(50));
            }
            if child_alive(&mut child) == Some(true) {
                let _ = child.kill();
            }
        }
        if let Ok(status) = child.wait() {
            #[cfg(unix)]
            {
                use std::os::unix::process::ExitStatusExt;
                if status.signal() == Some(libc::SIGKILL) || status.code() == Some(137) {
                    killed_oom = true;
                }
            }
        }
        killed_oom |= oom_killed();

        if let Some(s) = stop_srv {
            s.store(true, Ordering::Relaxed);
        }

        let cpu_after = cgroup_cpu_secs();
        let cpu_s = proc_cpu_s.unwrap_or(match (cpu_before, cpu_after) {
            (b, Some(a)) if a > b => a - b,
            _ => 0.0,
        });
        let peak_bytes = read_u64("/sys/fs/cgroup/memory.peak").unwrap_or(0);
        let peak_mb = peak_bytes as f64 / (1024.0 * 1024.0);

        key_latencies.sort_by(f64::total_cmp);
        let median_ms = key_latencies.get(key_latencies.len() / 2).copied();
        let worst_ms = key_latencies.last().copied();

        let fmt_opt = |v: Option<f64>, unit: &str| v.map_or_else(|| "n/a".into(), |x| format!("{x:.1} {unit}"));
        let first_str = first_screen_s.map_or_else(|| "n/a".into(), |x| format!("{x:.2} s"));
        let key_str = match (median_ms, worst_ms) {
            (Some(m), Some(w)) => format!("{m:.1} ms / {w:.1} ms"),
            _ => "n/a".into(),
        };
        let play_str = fmt_opt(play_cpu_pct, "%");
        let oom_str = if killed_oom { "yes" } else { "no" };
        println!(
            "| {label} | {first_str} | {key_str} | {peak_mb:.1} MiB ({peak_bytes}) | {cpu_s:.1} s | {play_str} | {max_threads} | {oom_str} |"
        );
    }
}

#[cfg(target_os = "linux")]
fn main() {
    linux::main();
}
