order: 246
risk: Radio directory search fails on lowercase country or capitalised kind, or alters what was typed on screen
test: `chilpa-radio` `directory_search_url_normalises_country_and_kind_case`
where: `cargo test --locked`
state: exists
