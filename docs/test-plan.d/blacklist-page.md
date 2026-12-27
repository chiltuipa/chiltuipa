order: 52
risk: The blacklist page shows a list that is not Chilpa's now (a change made elsewhere), lists something other than Chilpa's list, takes off or clears more than was asked, clears a list without the question, loses the list when it is switched off, or a key blocks without saying how to undo it
test: `tests/blacklist_page.rs`: the page and Chilpa's list agree after every change; `n` keeps, `y` clears only the open list; the switch keeps every entry; B and b are free in all three keymaps of Chilpa and are named in the keys sheet and the status line of the lists; the page keeps Esc and quit inside 80 columns; B twice leaves the list empty; Manage in the settings opens it; a row that is listed and still shown says so
where: `cargo test --locked`
state: exists
