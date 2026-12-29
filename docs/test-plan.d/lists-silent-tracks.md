order: 361
risk: Silent filler tracks before a hidden song are folded wrongly (a real song hidden, a short run folded), or left out of the queue while the setting is off or when they are not a run
test: `chilpa-chiltuipa-silent` unit tests (rule), `app::silent` unit tests (exact fold for 3, 2, 84, 9,999 ms and 10,000 ms, splits, start, end, two folds; opening and folding again; the queue with the setting on and off, a run of two, the chosen track; the `:skipsilent` word) and `config` tests (fails closed); the page and Enter by hand in tmux
where: CI (unit tests); tmux by hand
state: partial
