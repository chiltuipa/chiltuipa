order: 51
risk: Two pages lie over each other, a page opened from the cover view is not seen but takes the keys, a click or the wheel moves the list hidden under a page, a click answers or cancels a question
test: `tests/pages_together.rs`: settings, outputs, plugins and lyrics, each opened from each other and from the cover view: the only one seen, alone with the keys and the mouse, Escape goes back; every key with every modifier on every page (nothing under it changes, only the global keys pass); a change of what lies under closes the page; clicks on rows, headings, tabs and during questions
where: `cargo test --locked`
state: exists
