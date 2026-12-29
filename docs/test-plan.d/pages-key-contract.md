order: 56
risk: Full pages swallow keys that work everywhere, drift out of step with their key lines, lose the selected row when a sheet closes, or do nothing silently when an action cannot run
test: `tests/key_contract.rs` (one table test over all 7 full pages × all 23 contract actions × `vi`/`default`/`letters` keymaps, asserting every page-wins clash and verifying sync with Chilpa's `Scope::Both` + `EXTRA_EVERYWHERE`; user bindings override vi `h`/`j`/`k`/`l`; queue, lyrics, immersive and keys sheets return to the same row; impossible actions report a one-line notice; immersive over a page includes lyrics, shuffle, repeat, favorite, queue and tabs)
where: `cargo test --locked`
state: exists
