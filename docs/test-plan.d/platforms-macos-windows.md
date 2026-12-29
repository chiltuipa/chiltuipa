order: 250
risk: A system other than Linux x86-64 does not build, start, play or end cleanly
test: `.github/workflows/platforms.yml`: build, every test, a start in a real terminal (tmux, pseudo-terminal, Windows console), a song to a file bit for bit, the window closed; `tests/windows_console.rs`
where: GitHub's macOS 15 (Apple silicon) and Windows Server 2025 runners on pull requests (when source, packaging or workflow paths change) and pushes to `main`/`pre-launch`; Linux arm64, Intel Mac and Homebrew on request
state: partial
