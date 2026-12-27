order: 301
risk: The package build needs a system library the package image does not have (as `cannot find -lopus` in 0.3.0, #237), and this is first seen when a release is built
test: `-p chiltuipa` is built and its unit tests run the way the packages build it: in Chilpa's tree at the pin with our crates put in by `scripts/setup.sh`, inside `packaging/containers/old.Containerfile`, which has the Opus library but not its development files; seen red with the `bundled-opus` defaults of our four crates removed (`unable to find library -lopus`)
where: `ci.yml`, job `package build (chiltuipa)`: pull requests that can change `chiltuipa`, pushes to `main` and `pre-launch`, daily
state: partial: not a required check; a debug build of the program of the deb, the archive and the AppImage only (the Fedora builder and the Flatpak are not built here)
