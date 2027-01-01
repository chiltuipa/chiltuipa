# Test plan

What can go wrong, which test shows it, where that test runs, and whether it exists. Only
`exists` rows run today. A `planned` row is not a gate: nothing in it runs, and nothing may be
said to be checked by it.

The rows are files: one for each row in [`docs/test-plan.d/`](test-plan.d/), named `<area>-<slug>.md`. The pull
request that changes a test adds or updates its row file; nothing here has to be edited. The table of all rows is not in the
repository, so parallel changes do not conflict: `.github/scripts/test-plan.sh assemble` prints it, and the check
`test plan rows` shows it in its job summary.

States: `exists` (runs now), `partial` (runs, but covers less than the risk), `planned` (not
written or not running).

## Not covered

- Most sound cards. The program has played on one laptop through PipeWire. Exclusive output,
  external converters (DACs) and native DSD are untested; the tests play to a file.
- Anything but x86_64 for the packages. ARM64 runs the sound-path and library-safety tests in
  CI; the packages are x86_64 only.
- Music servers and plugins (the streaming services Chilpa can use). The tests use a synthetic
  local library; no server is contacted.
- Libraries of 100,000 tracks and more, except the grouping of albums in `chilpa-chiltuipa-copies`; scan, home page, albums page and search were measured once by hand on 100,000 synthetic files (see [known limits](known-limits.md)); scroll and queue are not tested, and no job repeats the measurement.
- The mouse beyond rows, double click, wheel, tabs, the progress line, the menu at the pointer and a click or the wheel on the shelves of the home page: a right click on a cover, the lyrics, the volume and the buttons of the player ([#1](https://github.com/chiltuipa/chiltuipa/issues/1)). Not tested in kitty, Ptyxis and xterm yet, only in tmux.
- A panic with the mouse on: the panic hook calls the same function as every other way out, but no test panics the program in a terminal.
- Braille displays, and screen readers other than Orca (see the screen reader rows in `test-plan.d/`).
- Chilpa itself. Its faults are Chilpa's; this plan covers the frontend and the packages.
