order: 351
risk: The outputs page lists something other than what the engine lists, says more than the engine says, or switches to the wrong output
test: `chilpa-chiltuipa-outputs` unit tests (cursor on outputs only, Enter asks for the output under it, words in the rows, short windows) and `crates/chiltuipa/tests/outputs.rs` against the real facade (stacks and route on screen, Enter chooses the output)
where: CI (unit and integration tests)
state: exists for: a key the page does not use keeps it open and a close releases the facade watch, the notice after a choice (asked, new engine error, stale error ignored), choosing the already-named output on a fresh profile or fallback stores it, Enter on an empty list, the cursor leaving a vanished output, the listing failure in the bar. Planned: a device held by another program (exclusive use, no hang) needs a second process holding a real sound device, which the CI hosts do not have; the engine's own error text is shown as it comes
