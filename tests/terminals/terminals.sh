# What differs between terminals: how each is started, which version it is, what its probe must say, how keys,
# the mouse and a picture of the window are made. Sourced by run.sh.

W=1600; H=900
FONT="DejaVu Sans Mono"

display_of() { case $1 in foot) echo wayland;; *) echo x11;; esac; }

start_display_x11() {
  export DISPLAY=:99 DISPLAY_KIND=x11
  Xvfb :99 -screen 0 ${W}x${H}x24 -nolisten tcp > "$CHECK_OUT/xvfb.log" 2>&1 & pids+=($!)
  for _ in $(seq 50); do xdotool getdisplaygeometry >/dev/null 2>&1 && break; sleep 0.2; done
  eval "$(dbus-launch --sh-syntax)"; pids+=("$DBUS_SESSION_BUS_PID")
  xdotool mousemove 5 5
}
start_display_wayland() {
  export DISPLAY_KIND=wayland WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman
  cat > "$CHECK_OUT/sway.conf" <<CONF
output HEADLESS-1 resolution ${W}x${H}
default_border none
for_window [app_id=".*"] fullscreen enable
CONF
  cp "$(command -v sway)" "$CHECK_OUT/sway-nocap"  # the packaged one carries a file capability the container may not give
  LIBSEAT_BACKEND=noop "$CHECK_OUT/sway-nocap" -c "$CHECK_OUT/sway.conf" > "$CHECK_OUT/sway.log" 2>&1 & pids+=($!)
  for _ in $(seq 50); do ls "$XDG_RUNTIME_DIR"/wayland-* >/dev/null 2>&1 && ls "$XDG_RUNTIME_DIR"/sway-ipc.* >/dev/null 2>&1 && break; sleep 0.2; done
  WAYLAND_DISPLAY=$(basename "$(ls "$XDG_RUNTIME_DIR"/wayland-[0-9] | head -1)"); export WAYLAND_DISPLAY
  SWAYSOCK=$(ls "$XDG_RUNTIME_DIR"/sway-ipc.* | head -1); export SWAYSOCK
  eval "$(dbus-launch --sh-syntax)"; pids+=("$DBUS_SESSION_BUS_PID")
}

shot() { if [ "$DISPLAY_KIND" = x11 ]; then import -window root "$1"; else grim "$1"; fi; }

# keys are named as xdotool names; "t:TEXT" types text; "w:N" waits
send() {
  local k
  [ "$DISPLAY_KIND" = x11 ] && xdotool windowfocus "$(window_id)" 2>/dev/null
  for k in "$@"; do
    case $k in
      w:*) sleep "${k#w:}"; continue;;
      t:*) if [ "$DISPLAY_KIND" = x11 ]; then xdotool type --delay 60 "${k#t:}"; else wtype -s 300 -d 60 "${k#t:}"; fi;;
      ctrl+*) if [ "$DISPLAY_KIND" = x11 ]; then xdotool key --clearmodifiers "$k"; else wtype -s 150 -M ctrl -k "${k#ctrl+}" -m ctrl; fi;;
      colon) if [ "$DISPLAY_KIND" = x11 ]; then xdotool key colon; else wtype -s 200 ":"; fi;;
      slash) if [ "$DISPLAY_KIND" = x11 ]; then xdotool key slash; else wtype -s 150 -k slash; fi;;
      *) if [ "$DISPLAY_KIND" = x11 ]; then xdotool key --clearmodifiers "$k"; else wtype -s 150 -k "$k"; fi;;
    esac
    sleep 0.4
  done
}
click() {
  if [ "$DISPLAY_KIND" = x11 ]; then xdotool mousemove "$1" "$2" click 1
  else wlrctl pointer move -5000 -5000; wlrctl pointer move "$1" "$2"; sleep 0.3; wlrctl pointer click left; fi
}
wheel() {
  local btn=5 scroll=10
  [ "${3:-down}" = up ] && { btn=4; scroll=-10; }
  if [ "$DISPLAY_KIND" = x11 ]; then xdotool mousemove "$1" "$2" click --repeat 3 --delay 80 "$btn"
  else wlrctl pointer move -5000 -5000; wlrctl pointer move "$1" "$2"; sleep 0.3; for _ in 1 2 3; do wlrctl pointer scroll "$scroll" 0; sleep 0.2; done; fi
}

# resizing: X11 windows without a window manager can be resized directly; sway changes the size of its output
window_id() { xdotool search --onlyvisible --class "$WINCLASS" | head -1; }
can_resize() { return 0; }
# To whole cells: a strip narrower than a cell at the edge belongs to no cell, the terminal may leave old colours in it.
resize_window() {
  local w=$((1100 / CW * CW)) h=$((640 / CH * CH))
  if [ "$DISPLAY_KIND" = x11 ]; then xdotool windowsize "$(window_id)" "$w" "$h"
  else swaymsg output HEADLESS-1 resolution "${w}x$h" >/dev/null; fi
}
window_cells() { # "COLS ROWS" after a resize
  local w h
  if [ "$DISPLAY_KIND" = x11 ]; then eval "$(xdotool getwindowgeometry --shell "$(window_id)")"; w=$WIDTH; h=$HEIGHT
  else w=$(swaymsg -t get_tree | jq '[recurse(.nodes[]?, .floating_nodes[]?) | select(.app_id? != null and .app_id != "")][0].rect.width'); h=$(swaymsg -t get_tree | jq '[recurse(.nodes[]?, .floating_nodes[]?) | select(.app_id? != null and .app_id != "")][0].rect.height'); fi
  echo "$((w / CW)) $((h / CH))"
}

# What chiltuipa --probe must say (the best this terminal has; tmux hides all but kitty's pictures)
expected_probe() {
  # through tmux only kitty keeps its pictures; the guide says the others get block characters
  if [ "$2" = tmux ]; then case $1 in kitty) echo "Kitty pictures";; *) echo "characters";; esac; return; fi
  case $1 in kitty) echo "Kitty pictures";; foot|xterm) echo "Sixel pictures";; *) echo "characters";; esac
}

WINCLASS=
winclass_of() {
  case $1 in
    kitty) echo kitty ;;
    xterm) echo XTerm ;;
    vte) echo Xfce4-terminal ;;
    alacritty) echo Alacritty ;;
    konsole) echo konsole ;;
    *) echo "" ;;
  esac
}
version_kitty() { kitty --version; }
launch_kitty() { WINCLASS=kitty; kitty --config NONE -o remember_window_size=no -o initial_window_width=$W -o initial_window_height=$H -o "font_family=$FONT" -o font_size=14 -o window_padding_width=0 -o placement_strategy=top-left -o hide_window_decorations=yes -o confirm_os_window_close=0 -o enable_audio_bell=no -o cursor_blink_interval=0 bash "$1"; }
version_xterm() { xterm -version; }
launch_xterm() { WINCLASS=XTerm; xterm +sb -ti vt340 -xrm 'XTerm*decTerminalID: vt340' -xrm 'XTerm*numColorRegisters: 256' -xrm 'XTerm*internalBorder: 0' -xrm 'XTerm*borderWidth: 0' -geometry 120x30+0+0 -fa "$FONT" -fs 14 -bg black -fg gray90 -e bash "$1"; }
version_vte() { xfce4-terminal --version; rpm -q vte291 2>/dev/null; }
launch_vte() { WINCLASS=Xfce4-terminal; xfce4-terminal --disable-server --hide-menubar --hide-scrollbar --hide-borders --geometry=120x30+0+0 --font="$FONT 14" -x bash "$1"; }
version_foot() { foot --version; }
launch_foot() { foot -o pad=0x0 -o "font=$FONT:size=14" -o colors.background=000000 -o csd.preferred=none bash "$1"; }
version_alacritty() { alacritty --version; }
launch_alacritty() { WINCLASS=Alacritty; alacritty -o window.dimensions.columns=120 -o window.dimensions.lines=30 -o window.position.x=0 -o window.position.y=0 -o window.decorations=\"None\" -o window.padding.x=0 -o window.padding.y=0 -o "font.normal.family=\"$FONT\"" -o font.size=14 -e bash "$1"; }
version_konsole() { konsole --version; }
launch_konsole() { WINCLASS=konsole; QT_QPA_PLATFORM=xcb konsole --separate --nofork -e bash "$1"; }
