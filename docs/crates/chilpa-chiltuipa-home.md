# `chilpa-chiltuipa-home`

The data of the home page: the sections, their order and size as Chilpa keeps them (`ui.home.sections`, read only), what to ask `chilpa-api` for each, and the first page. No terminal code; depends on `serde_json` only; [README](../../crates/chilpa-chiltuipa-home/README.md). It carries no user-visible text (titles are msgids Chilpa already holds), so no `.po` msgid comes with it. The page itself is `app/screens/home.rs`.
