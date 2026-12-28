order: 361
risk: The information page shows a track's rows from Chilpa's answers, keeps the heading rule, never panics on an odd answer, and never waits for the network
test: `chilpa-chiltuipa-info` unit tests and fuzz target `info_parse`; `tests/info.rs` (`:info` on an empty start, from the track menu, real tags, a file that is gone, closing while it loads)
where: CI (`ci.yml` test job; fuzz smoke job, 30 s)
state: partial
