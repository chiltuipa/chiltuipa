order: 305
risk: The install page shows a wrong version, a wrong checksum or a missing file, or fails for a reader
test: The page is built from a stored answer of the release API (a whole release, one without the AppImage, one file without a checksum): version, date, names, sizes and checksums come from it, a missing file drops its line and turns the run red, Homebrew is offered for install, update and removal only when the release has its macOS file, nothing is piped into a shell, nothing loads from elsewhere; axe (through pa11y) finds no WCAG 2.1 AA fault in light and dark
where: `tools/tests/install-page/test.sh` and the job `install page test` of `.github/workflows/install-page.yml`, on every change to the page
state: partial: the page is built and checked on every change; the daily run against the real release and the publishing need GitHub Pages switched on by the owner of the repository
