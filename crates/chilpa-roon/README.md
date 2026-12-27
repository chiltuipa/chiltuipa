# chilpa-roon

Roon's extension protocol as a Rust crate, for controlling Roon from Chilpa. This crate is the
core only: no terminal, no socket, no clock. It is written to be taken into Chilpa as it is
(MIT, edition 2021, Rust 1.96, versions as in Chilpa's `Cargo.lock`).

## What it does today

- **Framing (MOO/1).** `parse` reads one WebSocket binary frame into a `Message` (request,
  continue or complete; request number; headers; no body, JSON body or binary body). `encode`
  writes one, and refuses anything `parse` would refuse.
- **Limits.** Frame size, header count and line length are bounded (`Limits`); a claimed
  length is compared with the real one and never allocated; JSON depth is limited by
  `serde_json`. Names in the first line are printable ASCII. Header values carry no control or
  format characters (so no escape code and no U+202E). Text inside a JSON body (zone, artist and
  track names) is not checked by `parse`: the caller runs it through `display_text` before it is
  drawn. That function removes whole escape sequences (CSI, OSC and the like, 7-bit and C1),
  controls, bidirectional controls and zero-width marks.
- **Open limits.** `parse` bounds the frame at 16 MiB, and a JSON body of that size can take
  about ten times as much as a `Value`; the transport PR sets a smaller cap for JSON and must
  bound the message before it buffers it. `Debug` of a JSON body and the depth of a `Value` given
  to `encode` are bounded in the next PR.
- **No secrets in logs.** `Debug` for a message shows sizes, never the body (a registration
  body holds a pairing token), and errors never carry frame bytes.

Next, one pull request each: the service registry and pairing state machine (token storage is
the caller's), transport and browse services, then the glue that makes it an extension.

## Sources

Written from Roon's public extension interface, by reading the open-source
[node-roon-api](https://github.com/RoonLabs/node-roon-api) (Apache-2.0: `moo.js`, `moomsg.js`)
for the message layout. No code was copied; the crate is written anew, stricter than the
reference reader where noted above. No proprietary Roon binary or leaked material was used.
Roon's terms are to be read before a first release.

## Not covered

- A real Roon core. Nothing here connects to one; tests use bytes, and later a simulated core
  that speaks the same framing. A real core is tried only after the owner has allowed the
  extension once in Roon (Settings, Extensions).
- Roon Ready and RAAT, Roon's own audio transport: not public, so chiltuipa as a Roon-ready
  endpoint is out of scope. Sending sound into Roon (the audioinput service) is a later
  question.

## How it is tested

`cargo test -p chilpa-roon`: round trips of generated messages, thousands of random and mutated
frames (no panic), every prefix of a valid frame, hostile sizes and depth, escape codes in
names and headers, no token in a debug print. The generator has a fixed seed, so a failure
repeats. A fuzz target needs `libfuzzer-sys`, which Chilpa's lock does not have; it is added
with its reason once the parser set is complete.
