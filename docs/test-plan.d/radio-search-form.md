order: 246
risk: Radio directory search fails on lowercase country, uppercase kind, `US Virgin Islands`, or short names (`usa`, `u.s.a.`, `uk`, `u.k.`, `uae`), or alters what was typed on screen
test: `chilpa-chiltuipa-radio` `directory_search_url_normalises_country_and_kind_case` (all fields in lower, upper and mixed case; `US Virgin Islands`; `usa`/`u.s.a.` -> `US`, `uk`/`u.k.` -> `GB`, `uae` -> `AE`)
where: `cargo test --locked`
state: exists
