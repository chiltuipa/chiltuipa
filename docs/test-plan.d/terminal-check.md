order: 211
risk: A terminal shows the covers wrongly (missing, left behind, sent again and again), or the program leaves it in a bad state
test: chiltuipa runs in real terminals (kitty, foot, xterm with sixel, a VTE terminal, each also in tmux) with a generated library of covers of plain colours; a picture of the window and the bytes the program sent are checked (steps: start, probe, covers, walk home/shelves/search/album/menu/resize, counts of pictures and screen clears, keys/mouse, clean exit; `old_ref` proves red runs)
where: workflow `terminals.yml` (nightly, by hand, and for pull requests that touch drawing code); `tests/terminals`, `tools/terminals`
state: partial: kitty, foot, xterm, Xfce Terminal (VTE) and kitty in tmux pass; foot and xterm in tmux fail on #310; alacritty and konsole experimental; macOS and Windows terminals not run
