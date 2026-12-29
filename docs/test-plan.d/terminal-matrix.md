order: 210
risk: A terminal draws wrongly or reads keys differently
test: A matrix of terminals (kitty, xterm, VTE, iTerm2, WezTerm, tmux, a Linux console) with a recorded result for each
where: before a release; by hand today, as the table in docs/guide.md, "Covers in your terminal, tmux and ssh"
state: partial: kitty, foot, xterm, Xfce Terminal (VTE) seen by the automatic check ([terminal-check](test-plan.d/terminal-check.md)); the rest not tested
