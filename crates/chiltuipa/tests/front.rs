//! The process in front of a window that plays by itself (src/player/front.rs, #38): what the shell
//! hears of it. `front::split` forks, so it needs one thread: this test has no harness of its own
//! threads and starts itself again (`--probe MODE DIR`) for every case, so each case is a real
//! process the way a shell sees it. Only processes a case started are stopped, by the PID it noted.

#[cfg(not(target_os = "linux"))]
fn main() {}

#[cfg(target_os = "linux")]
fn main() {
    linux::main();
}

#[cfg(target_os = "linux")]
// The children are waited for with `waitpid` on their raw PID (to see stops, which `Child::wait` does not).
#[allow(clippy::zombie_processes, clippy::type_complexity)]
mod linux {
    use chiltuipa::overlay::lock_at;
    use chiltuipa::player::front::split;
    use chiltuipa::player::process::prepare;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    pub fn main() {
        let args: Vec<String> = std::env::args().collect();
        if args.get(1).map(String::as_str) == Some("--probe") {
            probe(&args[2], Path::new(&args[3]));
            return;
        }
        let (mut list, mut ignored, mut exact, mut only) = (false, false, false, None::<String>);
        let mut i = 1;
        while i < args.len() {
            match args[i].as_str() {
                "--list" => list = true,
                "--ignored" => ignored = true,
                "--exact" => exact = true,
                "--format" | "--color" | "--logfile" | "--test-threads" => i += 1,
                arg if arg.starts_with('-') => {}
                arg => only = Some(arg.to_string()),
            }
            i += 1;
        }
        let cases: &[(&str, fn(&Dir))] = &[
            ("exit_code_is_handed_on", exit_code_is_handed_on),
            ("death_by_signal_is_handed_on", death_by_signal_is_handed_on),
            ("stop_and_continue", stop_and_continue),
            ("sigterm_to_the_front_alone_reaches_the_child", sigterm_to_the_front_alone),
            ("a_signal_right_after_the_split_reaches_the_child", signal_right_after_the_split),
            ("a_killed_front_is_noticed", a_killed_front_is_noticed),
            ("release_prints_one_line_and_the_child_plays_on", release_prints_one_line),
            ("prepare_fails_without_a_runtime_folder", prepare_fails_without_runtime),
            ("prepare_binds_the_socket", prepare_binds),
        ];
        let matches = |name: &str| only.as_deref().is_none_or(|o| if exact { name == o } else { name.contains(o) });
        if list {
            if !ignored {
                for (name, _) in cases {
                    if matches(name) {
                        println!("{name}: test");
                    }
                }
            }
            return;
        }
        if ignored {
            println!("\n0 failed");
            return;
        }
        let mut failed = 0;
        for (name, case) in cases {
            if !matches(name) {
                continue;
            }
            let dir = Dir::new(name);
            let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| case(&dir)));
            drop(dir);
            println!("test {name} ... {}", if run.is_ok() { "ok" } else { "FAILED" });
            failed += usize::from(run.is_err());
        }
        println!("\n{} failed", failed);
        std::process::exit(i32::from(failed > 0));
    }

    /// A folder for one case; the child it noted is stopped when the case ends, whatever happened.
    struct Dir {
        path: PathBuf,
    }

    impl Dir {
        fn new(name: &str) -> Dir {
            let path = std::env::temp_dir().join(format!("front-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Dir { path }
        }

        fn child(&self) -> Option<i32> {
            std::fs::read_to_string(self.path.join("child.pid")).ok()?.trim().parse().ok()
        }

        fn wait_for(&self, file: &str) -> bool {
            until(|| self.path.join(file).exists())
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            if let Some(pid) = self.child() {
                // SAFETY: the PID this case's own child wrote; SIGKILL also ends a stopped one.
                unsafe { libc::kill(pid, libc::SIGKILL) };
            }
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn until(mut ready: impl FnMut() -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs(10);
        while Instant::now() < end {
            if ready() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    /// Starts the probe; the process it becomes is the one in front, as a shell would see it.
    fn start(mode: &str, dir: &Dir) -> std::process::Child {
        Command::new(std::env::current_exe().unwrap())
            .args(["--probe", mode])
            .arg(&dir.path)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap()
    }

    /// `waitpid` with its raw status; None when nothing happened yet.
    fn status(pid: u32, flags: i32) -> Option<i32> {
        let mut raw = 0;
        // SAFETY: the pid of a child of this process and a place for the status.
        let seen = unsafe { libc::waitpid(pid as i32, &mut raw, flags | libc::WNOHANG) };
        (seen == pid as i32).then_some(raw)
    }

    fn wait_status(pid: u32, flags: i32) -> i32 {
        let mut got = None;
        assert!(until(|| { got = status(pid, flags); got.is_some() }), "no change of state in time");
        got.unwrap()
    }

    fn alive(pid: i32) -> bool {
        // SAFETY: signal 0 only asks.
        unsafe { libc::kill(pid, 0) == 0 }
    }

    fn exit_code_is_handed_on(dir: &Dir) {
        let front = start("exit7", dir);
        let raw = wait_status(front.id(), 0);
        assert!(libc::WIFEXITED(raw) && libc::WEXITSTATUS(raw) == 7, "raw status {raw}");
    }

    fn death_by_signal_is_handed_on(dir: &Dir) {
        let front = start("kill9", dir);
        let raw = wait_status(front.id(), 0);
        assert!(libc::WIFSIGNALED(raw) && libc::WTERMSIG(raw) == libc::SIGKILL, "raw status {raw}");
    }

    /// The shell sees a stop of the process it started; when that continues, so does the child.
    fn stop_and_continue(dir: &Dir) {
        let front = start("stop", dir);
        let raw = wait_status(front.id(), libc::WUNTRACED);
        assert!(libc::WIFSTOPPED(raw), "the front did not stop with its child: {raw}");
        assert!(!dir.path.join("continued").exists());
        // SAFETY: the front this case started.
        unsafe { libc::kill(front.id() as i32, libc::SIGCONT) };
        assert!(dir.wait_for("continued"), "the child did not go on");
        let raw = wait_status(front.id(), 0);
        assert!(libc::WIFEXITED(raw) && libc::WEXITSTATUS(raw) == 3, "raw status {raw}");
    }

    /// A signal that reaches the front alone (not its group) is the child's to answer.
    fn sigterm_to_the_front_alone(dir: &Dir) {
        let front = start("wait", dir);
        assert!(dir.wait_for("ready"));
        let child = dir.child().unwrap();
        // SAFETY: the front this case started.
        unsafe { libc::kill(front.id() as i32, libc::SIGTERM) };
        let raw = wait_status(front.id(), 0);
        assert!(libc::WIFSIGNALED(raw) && libc::WTERMSIG(raw) == libc::SIGTERM, "raw status {raw}");
        assert!(until(|| !alive(child)), "the child outlived the SIGTERM sent to the front");
    }

    /// The child sends it at once, often before the front has its handlers: it must wait for them and
    /// not end the front. Many rounds, as the gap is short.
    fn signal_right_after_the_split(dir: &Dir) {
        for round in 0..40 {
            let front = start("term-at-once", dir);
            let raw = wait_status(front.id(), 0);
            assert!(libc::WIFEXITED(raw) && libc::WEXITSTATUS(raw) == 5, "round {round}: raw status {raw}");
        }
    }

    /// kill -9 on the process the shell shows: the window finds out within a moment and ends itself.
    fn a_killed_front_is_noticed(dir: &Dir) {
        let front = start("orphan", dir);
        assert!(dir.wait_for("ready"));
        let began = Instant::now();
        // SAFETY: the front this case started.
        unsafe { libc::kill(front.id() as i32, libc::SIGKILL) };
        wait_status(front.id(), 0);
        assert!(dir.wait_for("gone"), "the window did not see that its front was gone");
        assert!(began.elapsed() < Duration::from_millis(1500), "noticed after {:?}", began.elapsed());
    }

    fn release_prints_one_line(dir: &Dir) {
        let mut front = start("release", dir);
        // One line, not all of it: the child has the same stdout, so the end comes only when it is gone.
        let mut said = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(front.stdout.as_mut().unwrap()), &mut said).unwrap();
        let raw = wait_status(front.id(), 0);
        assert!(libc::WIFEXITED(raw) && libc::WEXITSTATUS(raw) == 0, "raw status {raw}");
        assert_eq!(said, "plays on\n");
        let child = dir.child().unwrap();
        assert!(alive(child), "the child ended with its front");
        assert!(!dir.path.join("alone").exists(), "looked too late to say that the child was still there");
        assert!(dir.wait_for("alone"), "the child did not play on by itself");
    }

    fn prepare_fails_without_runtime(dir: &Dir) {
        let mut probe = Command::new(std::env::current_exe().unwrap());
        probe.args(["--probe", "prepare"]).arg(&dir.path).env_remove("XDG_RUNTIME_DIR").stdout(Stdio::null());
        let out = probe.status().unwrap();
        assert!(out.success(), "the probe saw a wrong answer: {out}");
    }

    fn prepare_binds(dir: &Dir) {
        let mut probe = Command::new(std::env::current_exe().unwrap());
        let runtime = dir.path.join("runtime");
        std::fs::create_dir_all(&runtime).unwrap();
        std::fs::set_permissions(&runtime, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
        probe.args(["--probe", "prepare-ok"]).arg(&dir.path).env("XDG_RUNTIME_DIR", &runtime).stdout(Stdio::null());
        let out = probe.status().unwrap();
        assert!(out.success(), "the probe saw a wrong answer: {out}");
        // Not in front of a window of its own: nothing is bound, whatever the folder.
        let mut probe = Command::new(std::env::current_exe().unwrap());
        probe.args(["--probe", "prepare-nofront"]).arg(&dir.path).env("XDG_RUNTIME_DIR", &runtime).stdout(Stdio::null());
        assert!(probe.status().unwrap().success(), "prepare accepted a window without a process in front");
    }

    /// What the process does after `split`; the first thread of the program, as in main.rs.
    fn probe(mode: &str, dir: &Path) {
        if mode.starts_with("prepare") {
            let lock = lock_at(&dir.join("profile")).unwrap();
            let ok = match mode {
                "prepare" => {
                    let no_dir = prepare(true, Some(lock.clone())).err();
                    let no_front = prepare(false, Some(lock.clone())).err();
                    let no_lock = prepare(true, None).err();
                    no_dir.as_deref().is_some_and(|m| m.contains("The music cannot be left playing"))
                        && no_front.is_some()
                        && no_lock.is_some()
                }
                "prepare-nofront" => prepare(false, Some(lock)).is_err(),
                _ => prepare(true, Some(lock)).is_ok(),
            };
            std::process::exit(i32::from(!ok));
        }
        let Some(front) = split() else { std::process::exit(99) };
        if mode == "term-at-once" {
            // SAFETY: a valid set and time on the stack; the signal goes to the front, which is still there.
            let got = unsafe {
                let mut term: libc::sigset_t = std::mem::zeroed();
                libc::sigemptyset(&mut term);
                libc::sigaddset(&mut term, libc::SIGTERM);
                libc::sigprocmask(libc::SIG_BLOCK, &term, std::ptr::null_mut());
                libc::kill(libc::getppid(), libc::SIGTERM);
                let limit = libc::timespec { tv_sec: 5, tv_nsec: 0 };
                libc::sigtimedwait(&term, std::ptr::null_mut(), &limit)
            };
            std::process::exit(if got == libc::SIGTERM { 5 } else { 6 });
        }
        std::fs::write(dir.join("child.pid"), std::process::id().to_string()).unwrap();
        let touch = |name: &str| std::fs::write(dir.join(name), "").unwrap();
        match mode {
            "exit7" => std::process::exit(7),
            // SAFETY: the process itself.
            "kill9" => unsafe { libc::kill(libc::getpid(), libc::SIGKILL); },
            "stop" => {
                // SAFETY: the process itself; the front stops too and the case continues it.
                unsafe { libc::raise(libc::SIGSTOP) };
                touch("continued");
                std::process::exit(3);
            }
            "wait" => {
                touch("ready");
                loop {
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
            "orphan" => {
                touch("ready");
                while !front.gone() {
                    std::thread::sleep(Duration::from_millis(50));
                }
                touch("gone");
            }
            "release" => {
                front.release("plays on");
                std::thread::sleep(Duration::from_millis(400));
                touch("alone");
            }
            _ => std::process::exit(98),
        }
    }
}
