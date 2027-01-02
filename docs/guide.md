# chiltuipa user guide

chiltuipa is an independent project, not part of Chilpa. This guide says what works today, how to do it, and where something has to be done in desktop Chilpa for now.

How it was checked: every command below was run in a fresh Fedora 45 container with the rpm of the release, and the Flatpak was installed and started in a container. There was no sound device and no real account there. Things only a user has told us say **reported**. Where chiltuipa cannot do something yet, the open issue is linked, and [known limits](known-limits.md) lists them together.

## Contents

1. [Do I need Chilpa installed?](#do-i-need-chilpa-installed)
2. [Update](#update)
3. [Where is everything stored?](#where-is-everything-stored)
4. [What is in my library](#what-is-in-my-library)
5. [First start without music](#first-start-without-music)
5. [Add music](#add-music)
6. [Scan again, remove a folder, network shares](#scan-again-remove-a-folder-network-shares)
7. [Change a setting](#change-a-setting)
8. [Useful settings](#useful-settings)
9. [Choose the sound output](#choose-the-sound-output)
10. [What the line at the bottom means](#what-the-line-at-the-bottom-means)
11. [Plugins](#plugins)
    - [Plugins without the desktop Chilpa](#plugins-without-the-desktop-chilpa)
12. [Music servers](#music-servers)
13. [Keys](#keys)
14. [The command line](#the-command-line)
15. [Song Swarm](#song-swarm)
    - [Play a kind of music without end](#play-a-kind-of-music-without-end)
16. [Music in the background](#music-in-the-background)
    - [Control from the shell and status bars](#control-from-the-shell-and-status-bars)
17. [Covers in your terminal, tmux and ssh](#covers-in-your-terminal-tmux-and-ssh)
18. [Problems](#problems)
19. [Back up](#back-up)
20. [Remove everything](#remove-everything)
21. [With a screen reader](#with-a-screen-reader)

## Do I need Chilpa installed?

No. The player engine is inside chiltuipa. Install the package and run `chiltuipa`.

On Fedora 44 and 45 (x86_64) the package comes from COPR, and `sudo dnf update` then keeps it current. I ran these two commands in fresh Fedora 44 and Fedora 45 containers:

    sudo dnf copr enable aclater/chiltuipa
    sudo dnf install chiltuipa

If music plays in the background while you update, that player keeps the old version until you restart it: the next window says "Player of another build", and `:restart` saves, ends it and starts the new one at the same place (it plays again only if it was playing). `chiltuipa player --status` shows what plays, and stopping it with `chiltuipa player --stop` and playing again does the same.

`dnf copr enable` asks you to confirm, because COPR is not part of Fedora. The packages are signed: the repository file sets `gpgcheck=1` with the key of the COPR project, and dnf may ask you to confirm that key at the first install.

macOS installs with Homebrew, `brew install chiltuipa/tap/chiltuipa`, or from the signed archive. The other systems download the file of their system, see the [install page](install.md).

If you do have desktop Chilpa and you installed chiltuipa from the rpm, deb or archive, both use the same setup: library, plugins, music servers and stored passwords; the tab and key settings are each program's own. Both can run at the same time (see [running next to desktop Chilpa](#running-next-to-desktop-chilpa)).

The Flatpak is different: it has its own profile and shares nothing with desktop Chilpa.

To remove a library folder, press `T`, select it, and press `d`. Desktop Chilpa is at <https://github.com/vicrodh/chilpa> and its install page is <https://github.com/vicrodh/chilpa/blob/main/INSTALL.md>.

## Update

**Update desktop Chilpa and chiltuipa together.** Since 0.5.2 chiltuipa is built on Chilpa 0.1.7, and Chilpa 0.1.7 keeps its library in a new format (library version 76). The two programs share one library, so they have to speak the same version: with a library of desktop Chilpa 0.1.6 or older, chiltuipa asks first (below); once the library is version 76, Chilpa 0.1.6 and chiltuipa 0.5.1 no longer open it, and say to update. Both programs in one step: `sudo dnf update` (Fedora) or the install command of your system for each of them.

**What the library question means.** If your library is still from an older Chilpa (chiltuipa 0.3.0 to 0.5.1 and Chilpa 0.1.6 make version 72, chiltuipa 0.2.0 and Chilpa 0.1.5 version 60), chiltuipa does not start and changes nothing: it says so and offers two ways on.

1. Start the desktop Chilpa 0.1.7 or newer once. It raises the library itself.
2. Close desktop Chilpa and run `chiltuipa --upgrade-library`. It says which version your library has, where the copy will lie, and asks: "Type yes to go on:". Anything but `yes` leaves everything as it was. With `yes` the library is raised once, which can take a moment on a big one, and the program ends with "Start chiltuipa again."

Your ratings, hearts, plays and playlists are in the library and come over with it. What the Mood plugin found out about your songs comes over too, and the playlists it made stay, as ordinary playlists of yours. The library is raised once for each new format, and a library of a newer Chilpa than this chiltuipa knows is never written to (the message says to update chiltuipa).

**Where the copy lies.** Before the library is raised, a copy of it is kept beside it, named `library.db.before-upgrade`: `~/.local/share/chilpa/library.db.before-upgrade` for the rpm, the deb and the archive, `~/.var/app/io.github.chiltuipa.Chiltuipa/data/chilpa/library.db.before-upgrade` for the Flatpak. It is a whole copy and takes as much room as the library. To go back to Chilpa 0.1.6 and chiltuipa 0.5.1, close every program, put the copy in place of `library.db` and install the older versions; whatever you did after the update (plays, ratings, new music) is not in the copy. If the disk is full the upgrade says so and stops; nothing is lost, free room and run it again. If an upgrade was broken off in the middle and run again, a second copy may lie there with the old version in its name, `library.db.before-upgrade-72`: that is the one from before the first try, and the one to put back for an older Chilpa.

**The Flatpak** has its own application ID since 0.2.0 and its own library; see [I have the old Flatpak](#i-have-the-old-flatpak-before-020).

## Where is everything stored?

rpm, deb and the plain archive (the folders of the XDG standard; if you set `XDG_CONFIG_HOME`, `XDG_DATA_HOME` or `XDG_STATE_HOME`, those are used):

| What | Where |
| --- | --- |
| Settings (shared with desktop Chilpa) | `~/.config/chilpa/settings.conf` |
| Library (shared) | `~/.local/share/chilpa/library.db` |
| Plugins (shared) | `~/.local/share/chilpa/plugins/` |
| Music servers (shared) | `~/.local/share/chilpa/servers/` |
| Cache | `~/.cache/chilpa/` |
| chiltuipa's own setting (key line) | `~/.config/chiltuipa/config` |
| Log | `$XDG_STATE_HOME/chiltuipa/chiltuipa.log`, by default `~/.local/state/chiltuipa/chiltuipa.log` (`$XDG_RUNTIME_DIR` when there is no home) |

Flatpak (`~` is your home folder, the profile is inside `~/.var/app/io.github.chiltuipa.Chiltuipa`):

| What | Where |
| --- | --- |
| Settings | `~/.var/app/io.github.chiltuipa.Chiltuipa/config/chilpa/settings.conf` |
| Library, plugins, servers | `~/.var/app/io.github.chiltuipa.Chiltuipa/data/chilpa/` |
| Cache | `~/.var/app/io.github.chiltuipa.Chiltuipa/cache/chilpa/` |
| Log | `~/.var/app/io.github.chiltuipa.Chiltuipa/.local/state/chiltuipa/chiltuipa.log` (`$XDG_STATE_HOME` of the Flatpak) |

Passwords are not in these folders; see [music servers](#music-servers).

## What is in my library

To see and change what is in your library, open one of these pages by its name or with `:go` before it (for example `:settings` or `:go settings`):

- `:folders` (or `T`): local music folders. Add one (`a`), read them all again (`r`), or remove one (`d`).
- `:servers`: Navidrome, Jellyfin, Plex and Subsonic servers. Add, sync (`s`), turn off or on (`d`), or remove (`x`). An enabled server syncs by itself when chiltuipa starts and its last sync is older than an hour.
- `:plugins`: streaming, catalog and helper plugins.
- `:settings` (or `:go settings`): every setting, its value and an explanation. Enter changes it, or opens the page where it is changed (your servers, folders, plugins, outputs).

Every named page opens both as `:NAME` and as `:go NAME` (`:settings`, `:outputs`, `:plugins`, `:servers`, `:folders`, `:blacklist`, `:radio`, `:dj`, `:lyrics`, `:playlists`, `:home`, `:language`, `:info`). `:go album`, `:go artist` and `:go library` keep Chilpa's own meaning (the playing song's album or artist, and the library).

## First start without music

On a computer with no music, no server and no desktop Chilpa, the first page says there is no music yet and offers four ways. Each is one key and one click. Esc comes back. Nothing is asked, and nothing is signed in, until a way is chosen. `chiltuipa --help` names the four ways first.

| Key | Way | Page |
| --- | --- | --- |
| `a` | Add a folder of music | the folders of the library (`T`, then `a`) |
| `s` | Connect a music server | `:servers` |
| `p` | Add a service or another plugin | `:plugins` |
| `r` | Play a radio | `:radio` |

As soon as there is music, the page is the home page as always.

## Add music

Once, for each folder:

    chiltuipa --add ~/Music

or inside the program, type `:` and then:

    :add ~/Music

The folder is remembered and read. Albums appear as they are found. Flatpak: `flatpak run io.github.chiltuipa.Chiltuipa --add ~/Music`; the Flatpak may read only your Music folder, other folders need `flatpak override --user --filesystem=/path/to/folder:ro io.github.chiltuipa.Chiltuipa` (checked by `packaging/prove-flatpak.sh`).

**Several folders:** add them one at a time. Two `--add` in one start do not work: only the first is added, the second is refused with "a scan is already running" ([#44](https://github.com/chiltuipa/chiltuipa/issues/44)). Inside the program, wait until "Reading ..." is gone, then `:add` the next one. Adding one folder in one start and the next folder in the next start works. The same works on the folders page (`T`): `a` adds a folder.

A folder that does not exist, or a file instead of a folder, gives an error at the bottom and nothing is added.

## Scan again, remove a folder, network shares

**Scan again:** press `T` for the folders of the library. Press `r` on a folder (or inside it) to read only that folder again, or `R` to read all of them. When a file has been removed or replaced, the song says "File not found" in lists (a song of a music server or a plugin whose source is off or does not offer it says "unavailable") and "File not found. r reads this folder again" on the folders page. Press `s` on a folder to choose how often it is read again (by hand, at start, every 12 hours, every 24 hours, weekly). That setting is shared with desktop Chilpa (`library.scanPolicies`).

**When a file is replaced (for example MP3 replaced by FLAC):** Chilpa keeps the original song's ratings, hearts, plays and playlist entries on the original entry (marked unavailable once read again); a file under a new path or extension is added as a new entry.

**Remove a folder from the library:** press `T`, go to the folder and press `d`; chiltuipa asks, `y` takes it out. Your files are not touched, and Chilpa keeps your ratings and plays of its songs: they are back when you add the folder again.

**Network shares (NFS, SMB, a NAS):** mount the share first, with your system's own tools, and add the mounted folder. If the share is away or is an empty mount point when you start or read again, the albums stay listed and nothing is deleted (tested in `tests/folders.rs`: a folder was moved away, the albums were still there; the same holds when you read the library again while only the empty mount point is there, checked in Chilpa's library code and its unit test `a_folder_that_is_gone_or_an_empty_mount_point_does_not_answer`). Adding a path that is not there gives "No such file or directory". Playing a track whose file is away shows an error and does not crash (tested in CI). Flatpak: the share's mount point needs the folder override above.

## Change a setting

Inside the program:

    :set playback.gapless false

The key is completed with Tab. A value that is not allowed is refused with "Invalid preference value". Only `true` and `false` count for on/off settings.

**See the present value:** `:settings` or `:go settings` opens a page with every setting, its value and an explanation. Up and Down move, `/` searches, Enter or Right changes the setting (a toggle switches; Left goes back one choice or down 5 on a slider and does nothing on a toggle; Space and Backspace do nothing), Esc closes. A setting that touches playback, needs a restart, or is wide (ratings, offline mode, the proxy, library protection) asks first: press `y` to go on, any other key leaves it as it was. A button (Disconnect, Clear, Repair, Rescan) always asks and names what it does. A row marked "opens page" has a page of its own: Enter opens it with the cursor on the same server, plugin, folder or output, and Esc comes back to the settings with your search and the row as they were. `/` also finds a server or a plugin by its name, a folder of the library by its path, and an album that was taken out of the library by its title (Enter and `y` bring it back). A text, a path or a token is typed in a line under the list (Enter saves, Esc leaves it as it was; a token is not shown while you type it, and afterwards only as "set"). "browser" opens the sign-in address in your browser; where no browser can be opened (over SSH, or without a display) the whole address stands under the list, to copy. A row marked "fixed" that waits for another setting takes you to that setting. An "info" row tells how things stand (the size of a cache, how many tracks are analyzed), and Enter goes to the row that acts on it. "opens folder" opens the cache folder in your file manager, or shows its address where that cannot be done. Two switches for Chilpa's own online services stay off in this program; Enter says why. The order of the sidebar is not on the page, because only the window of desktop Chilpa has one. In a window of the background player, a setting that window cannot change is refused with the reason. The line under the list says "Changed" only when the setting reads back as asked, otherwise "Not saved". Ctrl+C and the quit key still leave the program. `~/.config/chilpa/settings.conf` has one `key = value` per line, and a setting you never changed is not in it; then Chilpa's default applies. In my run the file had the line `playback.gapless = false` after the command above.

**Edit the file by hand:** it is plain text and can be edited while chiltuipa (and desktop Chilpa) is closed. I changed `ui.keys.own` this way and the change was there, and kept, at the next start. Edit with the program closed, because the running program writes the file back.

Settings that only chiltuipa knows (the key line, the mouse, the colours, the first page, skipping silent tracks) are in `~/.config/chiltuipa/config`: `:keyline off` and `:keyline on`. The mouse is `:mouse off` and `:mouse on` (or `--no-mouse` for one run; `mouse = off` in the file); `double_click = 400` is the time for a double click in milliseconds. If the program is killed without a chance to clean up (`kill -9`, a power cut of the terminal), the terminal may go on sending mouse reports as odd characters: type `reset` and Enter, or `printf "\033[?1000l\033[?1006l"`, to switch it off.

**Infinite play:** `:infinite on` or `:infinite off` (without a word it switches) turns on Chilpa's Infinite play: when two songs are left in the queue, 25 more come in, like the last one, from your media server's own mix or from songs of your library that sound alike (needs Chilpa's analysis to have run); songs the blacklist hides and the last 200 plays are left out. It is the same switch as in the desktop Chilpa; "infinite" is shown in the line with the volume while it is on. The switch for infinite play is taken over from the desktop Chilpa's setting. The desktop Chilpa also asks Last.fm, through its own online service; chiltuipa [does not](#what-chiltuipa-does-not-ask-online).

The colours are `:theme terminal`, `dark`, `light`, `high-contrast`, `red` (the look of version 0.1.0: black, white text, red accent), `bunny` (light and calm), `ribbon` (white and pink), `turbo` (also `borland`), `chilpa` or `none`; the choice is kept as `theme = NAME` in the same file. `:theme` alone says which one is on.

- **Themes of Chilpa:** `:theme chilpa` follows the theme and the accent colour chosen in desktop Chilpa. Every theme of Chilpa's list also works by its name, such as `:theme nord`, `:theme dracula` or `:theme tokyo-night`. Text that would be hard to read is made darker or lighter until its contrast is at least 4.5:1 (7:1 for a theme of high contrast). chiltuipa never changes the theme of desktop Chilpa: `:set appearance.theme dark` is refused.
- **Your own theme file:** put a file such as `~/.config/chiltuipa/themes/evening.json` there and type `:theme evening`. The name has small letters, digits, `-` and `_` only. The file has `is_dark` (`true` or `false`) and eleven colours written as `"#rrggbb"`: `surface_main`, `surface_card`, `surface_elevated`, `text_primary`, `text_secondary`, `accent`, `danger`, `warning`, `success`, `border` and `favorite`, the same as in a theme made in Chilpa; `name` and `high_contrast` may stand there too. When something is missing or wrong, the colours stay as they are and a sentence says why. A file with the name of a theme of Chilpa, or `bunny`, `ribbon` or `turbo`, is used in its place.
- **After a change in the file:** `:theme reload` reads it again. `chiltuipa --check-theme FILE` checks a file without opening the window and prints the contrast of its colours.

The page the program opens on is `:start home` or `:start albums` (`start = albums` in the file). When a new version opens on the home shelves for the first time, covers sharpen briefly and one line notes what changed (`intro = off` in the file switches off the automatic start animation; `:intro` plays the current one again, and `:intro NAME` plays a named older one). It stays off automatically with a screen reader, `NO_COLOR`, `--art off`, over SSH or a slow serial line, or when reduced motion is set through `CHILTUIPA_REDUCED_MOTION=1` (or `REDUCED_MOTION=1`), `GTK_ENABLE_ANIMATIONS=0`, GTK 3/4 `settings.ini` (`gtk-enable-animations=false`), or KDE `kdeglobals` (`AnimationDurationFactor=0` under `[KDE]`). On systems where the desktop stores reduced motion elsewhere (such as GNOME dconf, macOS, or Windows), set `CHILTUIPA_REDUCED_MOTION=1` or `intro = off` in `~/.config/chiltuipa/config`.

**Signs** (#333): `:icons on` (the default, `icons = on` in the file) shows signs in the tabs, page headings, the `o` menu for Song Swarm, the player bar while radio or an endless Song Swarm plays, and in search results. `:icons off` turns all of them off at once without a restart (with `:icons off`, a source set to `:source icon` is named in words; `:source off` stays off). `:icons` alone says which is on. Signs are turned off by themselves where they cannot be drawn (the Linux console, `TERM=dumb`, xterm, `NO_COLOR`) and in screen reader mode, and drop on a narrow window before a word is cut.

**Where a search result comes from** (#244): `:source icon` (the default, `source = icon` in the file) puts a sign of two cells before every title. In kitty it is the service's own icon; one that has a single colour is drawn in the service's colour (Spotify green, Qobuz blue, Tidal white on dark and black on light). In any other terminal, and for a service without an icon, it is an emoji (a house for the library, a radio, headphones for podcasts) or a letter on the service's colour, two letters where a letter is taken; a source keeps its sign on every page. The same sign stands before the artist on a record's page and in the line of what plays; `:source word` shows the word in a column at the right, and under 100 columns leaves the cover out of the search page to make room for it; `:source off` shows neither. The row under the cursor names its source in its detail, `?` explains the sign, and screen reader mode always gets the word and never a sign. If you use a screen reader and hear signs or spelled characters (over ssh it cannot be recognised), start with `chiltuipa --screen-reader on`; see [With a screen reader](#with-a-screen-reader).

`:enter play` (`enter = play` in the file; the default is `open`, as in Chilpa) makes Enter play a playlist or a record from its first song, in the order shown; Right and `l` open it. A service's playlist says that it is loading, then starts. Artists always open, and so does everything on the shelves of the home page, where Right moves along the shelf. `:enter` says which is on. Regardless of `:enter`, `y` plays the playlist, album or artist under the cursor from its first song in every list, the search and the home page.

`:skipsilent on` (`skip_silent = on` in the file, off by default) leaves runs of silent filler tracks out of playback. It applies only when a track is started on a record's page; playing a whole record (the record's row in a list, or the play and queue actions of the whole record) does not honour it.

**Language:** `:language` or `:go language` opens the language menu with each language named in itself ("Deutsch", "日本語", "한국어") and saves your choice in Chilpa's settings (`appearance.language` on `:go settings` does the same). To override the language for one run only without saving it, start with `--language CODE` (`de`, `en`, `es`, `fr`, `ja`, `ko`, `nl`, `pt`, `ru`, `zh_TW`). A system set to Korean (`LC_ALL`, `LC_MESSAGES`, or `LANG` such as `ko_KR.UTF-8`) selects Korean automatically when no language is saved. The Korean translation was made by an AI and has not yet been read by a Korean speaker; corrections are welcome.

### What chiltuipa does not ask online

Chilpa runs two online services, `api.chilpa.app` (Last.fm, artist texts and pictures, the Discogs sign-in and backup) and `lyrics.chilpa.app` (lyrics for a song that has none of its own). They are for Chilpa's own builds: they refuse a build without their key, and every refused request still counts against a daily limit meant for others. So chiltuipa never asks them, in the window, in the player without a window and in one-shot commands. In Settings the two switches ("Chilpa proxy", "Chilpa lyrics API") show as Off with the reason and cannot be changed there; `:set integrations.proxy.enabled ...` and `:set integrations.lyrics.service ...` say why and write nothing; your settings file is not changed, so a desktop Chilpa beside chiltuipa keeps its own.

What goes on as before: lyrics in the file's tags, in a `.lrc` beside it, in an offline copy or on your music server; MusicBrainz and cover art; your own Discogs account, plugins and music servers; offline mode. What stops: lyrics found online (the lyrics page says so), Connect for Last.fm (it says so; a Last.fm account made in Chilpa sends nothing from here), and the artist texts and pictures that come through Chilpa's proxy. If you run a lyrics service of your own, name it in `CHILPA_LYRICS_SERVICE` before you start chiltuipa: it is used, and the switch is then yours.

## Useful settings

Tested in the container, accepted and written to the settings file, except where noted. Defaults are from Chilpa's code.

| Key | Values | Default | What it does |
| --- | --- | --- | --- |
| `audio.backend` | a sound stack, for example `alsa` | the system's | Where the samples go; switches to the first output of that stack. Only stacks your system has are accepted. |
| `audio.device` | an id from `chiltuipa --outputs` | the system's | The output. It must be an output of the stack in use; change `audio.backend` first or start with `--output`. |
| `audio.exclusive` | `true`, `false` | `false` | Only chiltuipa plays on the output; other programs wait. A card used directly through ALSA is always alone. |
| `audio.dsdMode` | `native`, `dop`, `pcm` | depends on the output | How DSD is played. Which values are allowed depends on the output: `dop` was accepted on a card used directly through ALSA. |
| `audio.alsaPlugin` | `hw`, `plughw`, `pcm` | | For ALSA cards: `hw` plays the samples untouched or refuses them, `plughw` converts what the card refuses, `pcm` is shared. Changing it changed the output to the `alsaplug:` id. |
| `playback.gapless` | `true`, `false` | `true` | One track straight into the next, also on speakers (see [the sound output](#choose-the-sound-output)). |
| `playback.normalize` | `true`, `false` | `false` | Level the loudness across tracks. Chilpa says this breaks strict bit-perfect. |
| `playback.keepQueue` | `true`, `false` | `true` | Reopen the queue where you left it. |
| `keymap` | `vi`, `letters`, `default` | `vi` in chiltuipa | The keymap; see [Keys](#keys). |

In the program, Tab after `:set ` cycles through the matching keys Chilpa knows (type a prefix such as `:set playback.` to narrow the list). Many are about the desktop window and do nothing here; chiltuipa says "cannot be changed from the console version" for those it cannot apply. The settings of Chilpa's Moods (`moods.`) are neither listed nor changed here: Moods runs in the desktop Chilpa only, and `:set` says so.

## Choose the sound output

In the program: `:outputs` lists the sound stacks and their outputs on this computer, followed by any speakers found on your network (Sonos, other UPnP/DLNA, Chromecast, BluOS) by their own names; Up and Down move, Enter uses the one under the cursor, Esc closes. Speakers appear as answers arrive while `:outputs` is open (discovery stays off in offline mode), and speakers that leave the network are marked `Unavailable`. Choosing an output of this computer brings music back from a speaker.

Beside each sound stack and output of this computer stands whether the music can reach the sound card bit for bit: "unchanged (bit-perfect)", "unchanged when exclusive" (only while chiltuipa has the output for itself, `:set audio.exclusive true`), or "may be converted" (the stack mixes or resamples). Nothing stands there while it is not known.

You can also switch by name with `:output "Sonos Move"`; if a name is not found or matches more than one output, chiltuipa explains with the names there are.

While music plays on a speaker, play, pause, next, previous, seek, volume, and mute act on the speaker, and the bottom line names it. If a speaker refuses a format or volume command on songs, chiltuipa shows one sentence and stops there without skipping through the queue. With `playback.gapless` on, a Google Cast, Sonos or DLNA speaker is told the next song half a minute before the end, so that it can fetch it and go on by itself; a skip, a seek, a changed queue, shuffle and repeat replace that song. A speaker that does not take it, or does not say what it plays, gets the next song when the one before is over, with a short silence. Each song goes out as the file it is, also when the next one has another sample rate: whether a speaker changes the rate without a pause is up to the speaker. This is in the Linux packages; the macOS and Windows programs load each song when the one before is over. Music server and plugin songs stream to a speaker when they provide original byte ranges. Built-in internet radio also plays on speakers: chiltuipa resolves playlists and redirects on this computer and hands the station's own address to the speaker (with no incoming port opened here and the local relay kept on `127.0.0.1`), reads song titles itself when the speaker does not report them (the cost in data: a station that offers its title apart from the sound, by a stats page or by HLS tags, costs 1 to 4 KB every 15 seconds, well under 1 MB an hour; a station that does not costs one stretch of its sound up to its first title block, usually 8 to 16 KB and never over 64 KiB, every 20 seconds, so around 3 MB an hour), restarts live on resume, and keeps one session owner at a time when moving between a song and a station. If a speaker refuses a station's format or stream, or takes it and gives no sound, chiltuipa explains in one sentence and plays the station on this computer (a new start never reconnects to a speaker by itself). A station that has played on the speaker and stops there is shown as stopped, with a sentence that says so; no sound starts on this computer by itself, but the station plays here when you start it again. Offline mode stops a station on a speaker, as it stops one on this computer.

From the shell, list the outputs and leave:

    chiltuipa --outputs

One line each: the id, the name, what it supports, and `bit-perfect` when Chilpa can hand the samples over untouched. Example lines (a list from a machine with these cards):

    system:default	Wherever the system is sending sound	
    alsa:hw:1,0	HD-Audio Generic	internal · up to 24 bits / 192 kHz	bit-perfect
    alsaplug:plughw:1,0	HD-Audio Generic	internal · up to 24 bits / 192 kHz

`system:default` follows your sound server's choice. `alsa:hw:` is the card used directly. `alsaplug:` is the same card with conversion. `alsapcm:` is the card as ALSA sets it up, shared.

Choose one, from now on:

    chiltuipa --output alsa:hw:1,0

The choice is saved in `settings.conf` (`output = ...`) and is the same in desktop Chilpa. Flatpak: `flatpak run io.github.chiltuipa.Chiltuipa --outputs`.

**A DAC and exclusive use:** an external converter shows up as its own `alsa:hw:` line, marked `bit-perfect`. Play to that line, and `:set audio.exclusive true` if your sound server shares the card. Chilpa's sound engine does the playing. A friendlier output page is [#17](https://github.com/chiltuipa/chiltuipa/issues/17).

## What the line at the bottom means

While a track plays, the lines above the keys look like this (a FLAC file played to a file output in my test):

    ▶ Song 2  Ada Quartet · First Light
    0:00 ───────────────────────────────── 0:04
    ● Unchanged samples  FLAC · 16-bit / 44.1 kHz → 44100 Hz · 16 bits · stereo
    volume 100% · 2/3  Write to a file · File · direct

- Third line: what Chilpa reports about the samples. `Unchanged samples` (bit-perfect) means the engine sends exactly what is in the file. With the volume under 100% it says `Processing active: Volume`, because the volume changes the samples (tested).
- `Path unverified` is Chilpa's wording for: Chilpa changes nothing, but it cannot prove what happens after it hands the samples over, for example through a sound server.
- Fourth line: volume, position in the queue, then the output name, the sound stack and `direct` or `shared`. `direct` means the output is not shared with other programs, `shared` means other programs can use it too. A direct ALSA card shows `volume fixed`: the volume is the card's, Chilpa does not scale the samples. The volume is remembered between starts (the same setting as Chilpa's own); a stored value that is no number from 0 to 100 becomes 30 %.

## Plugins

A plugin adds a source (radio, podcasts, a streaming service) or a feature (an equaliser). Plugins are Chilpa's: you install and approve them in `:plugins`, and with the same profile they are shared with desktop Chilpa. Chilpa's own page about them is <https://github.com/vicrodh/chilpa/blob/main/docs/plugins.md>.

**Where they come from:** the official catalog (<https://github.com/vicrodh/chilpa-plugins>) is built into desktop Chilpa; plugins by other authors are listed in Chilpa's [third-party list](https://github.com/vicrodh/chilpa/blob/main/docs/third-party-plugins.md). A plugin is a ZIP package.

**What chiltuipa can do with plugins today:** catalog, install, permissions, updates, local ZIP packages, external repositories, and a plugin's settings and sign-in forms work directly from `:plugins` without running desktop Chilpa ([#339](https://github.com/chiltuipa/chiltuipa/issues/339)). Not there yet: a plugin's own browsing pages outside its settings form ([#20](https://github.com/chiltuipa/chiltuipa/issues/20)).

| Step | From chiltuipa | How |
| --- | --- | --- |
| Install from catalog | yes | `:plugins`, `Tab` to Catalog (`/` searches), `i` installs, review and `y` approves permissions |
| Turn on, approve | yes | `:plugins`, `Enter` (or `e` in narrow windows): it shows full permissions on the right, `y` allows |
| Sign in | yes | `:plugins`, `s` on the plugin: type secrets/codes or open the sign-in link (SSH shows address and code to copy) |
| Configure | yes | `:plugins`, `s`: text, secret, toggle, select, copy, actions, links, and integration settings |
| Update | yes | `:plugins`, `Tab` to Updates, `c` checks, `U` installs the selected update (`Space` toggles automatic updates) |
| Local ZIP / Repositories | yes | `:plugins`, `z` for a ZIP file; `R` to add (`a`), refresh (`r`) or remove (`u`) repositories |
| Turn off, remove | yes | `:plugins`: `Enter` (or `e` in narrow windows) turns it off, `u` removes it after a second question |
| Use | yes | Search with `/`; results are under "Sources" |

### Plugins without the desktop Chilpa

- **Layout and navigation:** `:plugins` shows the plugin list on the left (28 to 44 columns, one row per plugin with name and state) and the selected plugin's name, author, version, description, state, permissions, active prompts, messages, and keys on the right. Moving in the list updates the right side at once; `PageUp` and `PageDown` scroll long right-side text. Under 80 columns only one side is shown at a time: `Enter` opens the right side (`Up`, `Down`, `PageUp`, `PageDown`, `Home`, `End` scroll it; `Enter` does nothing there while `e`, `i`, `U`, `s`, `u` act as named on the key line), `Esc` returns to the list, and `e` turns an installed plugin on or off from the list too. Missing system package notices also appear in the narrow Catalog list before `i` installs. A mouse click on the left selects a plugin (a second click activates it), and the wheel scrolls whichever side the pointer is over (left-pane wheeling is ignored while settings, repositories, or a question is open on the right). In screen reader mode the page stays one column in a fixed order with the cursor on the selected row, and `PageUp`/`PageDown` scroll long details below the list.
- **Browse and install:** Open `:plugins` and press `Tab` (or `Left` / `Right`, or `1`/`2`/`3`) to switch between **Installed**, **Catalog**, and **Updates**. In Catalog, `/` narrows on the left by name, author, category, or description; `i` installs the selected plugin. What is installed is listed at once, also without a network; the catalog and the updates come later, with "Reading the catalog…" until then. Catalog lists compatible plugins that are still uninspected, already valid, or incompatible, so a plugin stays listed after inspection. Chilpa verifies every package's checksum before installing.
- **Missing system requirements:** Before you install a plugin that needs them, Catalog lists any missing host tools with their package names: `bubblewrap` when `/usr/bin/bwrap` or user namespaces are missing, and `chilpa-web-sign-in` when Chilpa's web sign-in helper is not installed.
- **Full permissions and third-party warnings:** Turning on an installed plugin (`Enter`), finishing a new install, installing a compatible plugin, or applying an update that adds new capabilities shows every permission Chilpa lists. A `y` counts only when you have scrolled to the end, and not within 1.2 seconds of the `y` before it: a key held down repeats faster than that, so it answers nothing. If you pressed `y` too early, wait that long before you press it again. With a screen reader the question comes in pieces of one line, the keys first: `Down` reads the next piece, `Up` the one before, and `y` counts when you have heard the last one.
- **Settings and sign-in (`s`):** Opens the plugin's own form (`text`, `secret`, `number`, `path`, `toggle`, `select`, `copy`, `links`, `actions`, destructive confirmations, and `Tab` for Integration settings). A typed path is sent as a `file://` URL (on Windows too, `C:\Music` as `file:///C:/Music`); one that names no file here is not sent, and the page says so. Account, files, and cache actions ask twice; replacing settings asks once. Secret fields draw dots only, are excluded from screen-reader speech and typed-ahead bursts, and are overwritten in memory after they are sent; copies made on the way to Chilpa are freed but not overwritten ([known limits](known-limits.md)).
- **Browser and SSH sign-in:** Links open in `chilpa-web-sign-in` (if present) or your local browser (on Linux only when there is a display); the form refreshes quietly (`wait`) while waiting for sign-in to complete. Over SSH (`SSH_CONNECTION` or `SSH_TTY`), no local browser is started; the address and any device code are shown to copy. The address stands without border or indent, taking the full terminal width whenever the right side is too narrow so addresses and codes stay whole on full rows for copying (a line break copied with it has to go; browsers drop it from the address bar).
- **Updates, ZIP packages, and custom repositories:** In Updates, `c` checks for updates, `U` installs the selected one (asking for permissions again if it wants more access), and `Space` toggles automatic updates. Press `z` to install from a local ZIP file (shown with a trust warning); a path that cannot be resolved stays on the prompt with the error. `R` manages extra repositories (`a` adds a URL, `r` refreshes, `u` removes after two confirmations). Tested against Chilpa's real facade with a mock HTTP catalog, a mock process-plugin test server, local ZIP archives, and simulated SSH; no real online streaming account was used.

**Unpacking a package yourself:** I unpacked the official Radio package (its checksum matched the catalog) into `~/.local/share/chilpa/plugins/app.chilpa.radio/` and started chiltuipa. The plugin did nothing: a search showed "Nothing here", no message, and no approval was recorded. A plugin that sits in the folder is not approved and does not run. That is on purpose. From Chilpa's code: it writes what you approved into `plugins/approvals.json` when you approve in desktop Chilpa, and you can read that file. So unpacking saves nothing: you still approve once, in `:plugins` or in desktop Chilpa, after which the plugin works in chiltuipa. Do not copy an `approvals.json` between computers or edit it; approve the permissions yourself, where Chilpa shows them.

**Which kinds play today:**

| Kind | Plays in chiltuipa |
| --- | --- |
| Local library | yes; tested with FLAC, WAV and DSD (DSF) files |
| Radio plugin | yes (reported by a user) |
| Music server tracks | yes (reported by a user), see [music servers](#music-servers) |
| Streaming plugins such as Qobuz and Spotify | they play since 0.1.176 ([#33](https://github.com/chiltuipa/chiltuipa/issues/33)); no real account was available to check them in the container, tell us if one fails |
| Podcasts, playlist importer, DSP, Mood, Nest | no live plugin run recorded yet |

Plugins that run as separate programs need `bubblewrap` and user namespaces, as in desktop Chilpa; chiltuipa does not install them. The Flatpak has the network permission, so servers, radio and online plugins can work in it. `packaging/prove-flatpak.sh` checks whether `bubblewrap` is present inside the Flatpak sandbox.

## Radio without a plugin

`:radio ADDRESS` plays an internet radio station over `http` or `https`, including `.m3u`, `.m3u8` (including live HLS with ADTS AAC, MP3, or fragmented MP4 AAC and lossless FLAC segments) and `.pls` station lists (picking the best playable quality or first address that answers). HE-AAC v1 (SBR), HE-AAC v2 (Parametric Stereo), multi-frame ADTS AAC packets, chained Ogg (Vorbis, Opus, and lossless FLAC across song changes without reconnecting), and FLV streams (extracting AAC or MP3 audio) play through the relay in full quality with song titles, sniffing stream bytes rather than trusting server `Content-Type` headers, while plain AAC-LC, MP3, and other formats pass through unchanged. From a shell, `chiltuipa --radio ADDRESS` starts directly on the station. An address given with `--radio` is visible in the process list to other users on the machine; use `:radio` for an address that carries a token. Encrypted HLS (`#EXT-X-KEY` other than `NONE`, or encrypted fMP4 `pssh`/`enca`/`senc`) is refused with a clear message.

- **The queue:** a station takes the place of the queue: what was in it is gone when the station starts to play. A station that cannot be opened changes nothing; what played goes on, and `Space`, next and previous stay with it.
- **Player bar:** shows a radio sign (in words in screen reader mode, never an emoji), the station name, the song it announces, and `Live` with no progress line.
- **Keys while playing:** `Space` stops and restarts the station; next and previous switch between saved stations. This also works with no window: the background player holds the station, steps through your saved list and joins a broken stream again, and a window that attaches shows it. Pressing your immersive view key (`z` in the vi keymap) on `:radio` covers the page with the immersive view, and the same key or `Esc` returns to the same row. Inside the immersive view for a live station (or opened from `:radio`), `j`/`k` and `↑`/`↓` step to the next and previous saved station (or search result when opened from search results): the station name shows at once, and it connects about half a second after the last key (pressing `Esc` or the immersive key before then cancels the connect). `h`/`l` and `←`/`→` step through the pictures available for what is on (cover, artist photo, station logo, drawn radio) and do not close the immersive view or seek a live stream. When a live station has no cover, artist photo or station logo, the immersive view and the queue/lyrics cover box draw a large table radio with characters in every terminal (or as a cached pixel picture in kitty; `NO_COLOR` and `:theme none` fall back to characters); screen reader mode skips the drawing and hears nothing new when a picture arrives.
- **Song pictures and privacy:** When a station announces `Artist - Title`, chiltuipa picks the first picture found in this order: (1) an album cover from your own library matching both artist and title (nobody is asked; album and year appear when the match is certain), (2) an album cover from MusicBrainz and the Cover Art Archive (front cover, 500 px) when both artist and title match, preferring an official album by that artist over singles, EPs and compilations (the release year appears only when MusicBrainz gives the release group's first release date, never from a reissue pressing), (3) an artist photo matching the full name (your library's chosen artist picture first when unique, then Chilpa's artist pictures; two artists with one name show no photo), (4) the station's own logo when Radio Browser names one (`favicon`), (5) the drawn radio. Chilpa's own song cover search is left out because it goes through `api.chilpa.app`. Advertisements, news and jingles show the radio. Each song is asked at most once and answers and misses are kept in memory; transient failures fall through to the artist photo or logo meanwhile, retry while the same song plays (after about 15 seconds and once more after about 45 seconds) and at the next announcement; late answers never replace the next song. Who is asked and what is sent: song covers send only the cleaned artist and song title (and, when needed for the year, one extra release-group lookup) directly to MusicBrainz (`musicbrainz.org`, keeping at least 1.1 seconds between cover questions, with `chiltuipa`'s name, version and repository address) and fetch the cover from the Cover Art Archive (`coverartarchive.org`, redirecting to `archive.org` hosts) into a bounded cache under `chiltuipa/radio-covers`, never sending the station name or address; artist pictures ask MusicBrainz (`musicbrainz.org`), Wikidata (`www.wikidata.org`) and Wikimedia Commons (`commons.wikimedia.org`, `upload.wikimedia.org`, `thumb.wikimedia.org`) with only the artist name, never the station name or address. An artist photo request waits at least 1.1 seconds after the last cover question before starting, though Chilpa's own MusicBrainz lookups (artist pictures, `:info`, and `:swarm similar on`) run on Chilpa's separate 1.1-second clock. Station logos ask only the logo host named by Radio Browser, never the station address or song title. Nothing is asked online when offline mode (`integrations.offline`) is on or online lookups (`integrations.musicbrainz.enabled`) are off. HLS stations often announce no song and keep the logo or the radio. Covers and station logos are checked to be PNG or JPEG, fetched with the same private-host and redirect checks as stations, and kept in bounded caches under `chiltuipa/radio-covers` and `chiltuipa/radio-logos` (station logos capped at 1 MiB). This also works in a window attached to the background player.
- **Saved stations:** `:radio` alone opens your saved list (`chiltuipa/stations.json` in the config folder, which can be copied; an entry whose address is not valid is left out at the next save): `Enter` plays, `a` saves the playing station, `A` adds an address, `e` renames, `Alt+↑`/`Alt+↓` reorders, and `d` removes after a confirmation question.
- **Directory search:** press `s` or `/` on `:radio` (or run `:radio search`) to search Radio Browser (`de1.api.radio-browser.info`) by name, country and kind. Nothing is sent until you press Enter, and the page states who is asked; each result shows its host. Name, country and kind do not depend on capitals (each word of a country is capitalised, `US Virgin Islands` keeps `US`, two-letter countries and `usa`/`u.s.a.`, `uk`/`u.k.`, `uae` are sent as `countrycode` `US`, `GB`, `AE`, and kinds are lower-cased), and what you typed stays as typed on the screen. Stations without a playable audio codec are left out, and the page and screen reader say how many were left out.
- **Errors and reconnect:** failures are shown as one sentence (no network, not a station, unsupported format). A station that breaks off is joined again up to three times; the count starts anew after ten seconds of sound. What you end yourself is not joined again: stop, `:queue clear`, the sleep timer, "Stop after this track". Addresses with embedded user names or passwords are refused, and queries are redacted from logs. A public playlist or stream cannot send the player to a loopback or private address (the shared range `100.64.0.0/10` counts as private), including through redirects during fetch, probe, and playback. A name that answers with both public and private addresses is not opened, and the message says so (a `.local` name is always your own). A station that was public when you started it may not turn private when it is joined again. A station from the directory search, also one you saved from there, never leads to a private address; when it is your own station at home, add its address by hand (`A` on `:radio`) and play it from the list. A `stations.json` over 4 MiB is not read.
- **Background player:** works with `:q` while playing, `:detach` and `chiltuipa player`. Stations from Chilpa's radio plugin stay where they are.
- **Network speakers:** radio stations also play on Sonos (`x-rincon-mp3radio://`), other UPnP/DLNA renderers (non-seekable live flags), Chromecast (supported progressive audio streams; HLS is refused with a fallback to this computer), and BluOS players chosen in `:outputs` or with `:output NAME`, with full support for song titles, covers, immersive view, next/previous, pause/resume (restarting live), bidirectional volume, sleep timer, `:detach`, and second windows.
- **After a restart:** the station that was on comes back stopped, with its name; `Space` joins it again. Nothing connects before that. With "keep the queue" off in the settings it does not come back. The names and addresses of the last 20 stations are kept in `chiltuipa/last-radio.json`, whatever that setting says; a station without a known name shows its host.

## Music servers

Navidrome, Jellyfin, Plex and Subsonic servers (and DLNA) are Chilpa sources. Their albums show in chiltuipa's library next to your files and play like them (reported by a user, with desktop and chiltuipa on one rpm setup).

**Add one:** `:servers`, then `a`, then `1` for Navidrome or another OpenSubsonic server, `2` for Jellyfin, `3` for Plex; type or paste the address, then user and password (each once it is asked for; what is typed while the server is being asked is dropped and the page says so; when the user name was among it, the cursor waits in the password field), and choose the libraries. On the list `s` syncs a server, `d` turns it off or on, and `x` removes it after a question that says what leaves the library with it (`y` removes, any other key keeps it). Tested with live Navidrome and Jellyfin containers in CI (`navidrome-live`); Plex has no live container test yet. DLNA servers and offline copies of albums cannot be set up here yet ([#19](https://github.com/chiltuipa/chiltuipa/issues/19)); use desktop Chilpa: Settings, Servers.

**Where the password goes:** into the system's key store (libsecret on Linux), not into a file. Where no key store is running (as in my container, where the log said so), Chilpa derives the key from the machine instead, so stored passwords cannot be copied to another computer. After you restore a backup on another machine, you sign in to each server again.

**Sync:** Chilpa copies a server's catalogue into the library. A sync that was cut short removes nothing (Chilpa's own behaviour, covered by its test `a_record_the_server_no_longer_has_leaves_and_a_sync_that_is_cut_takes_nothing`). At startup, Chilpa automatically syncs every enabled server whose last sync is missing or older than an hour; you can also start a sync any time with `s` on `:servers`. A large server takes minutes, and a sync that is cut short begins at the first page again the next time (the songs it read stay). So on Linux `:q` in the middle of one closes only the window: the sync goes on in the background, the shell says so, and the player ends by itself 30 minutes after it, or after six hours if the server never gets to the end. `:qa`, `quit_stops_music = on`, a closed terminal (unless the window belongs to a player) and the end of your login do end it.

**Server away:** part of [#10](https://github.com/chiltuipa/chiltuipa/issues/10) (no live test of an unreachable server yet).

## Keys

chiltuipa uses vi keys unless you chose another keymap; the tables are [below](#works-everywhere). In the vi keymap `h`, `j`, `k` and `l` do exactly what Left, Down, Up and Right do on every page (`l` opens the row or plays the song, `h` goes back); while text is typed they are letters, and a letter you gave to an action in Chilpa's keymap editor keeps that action. One key contract governs every full page (`:radio`, `:go settings`, `:outputs`, `:plugins`, `:folders`, `:blacklist`, `:servers`) and the immersive view opened over one: every action that works everywhere works there too, with your own bindings. Only three exceptions hold a key back: while text is being typed, while a question is open (quit always works, and `:` and `?` work over a plugins question), and for an unshifted letter or navigation key that the page itself shows in its key line (each page's key line is built from the same table). Opening the queue, lyrics, keys sheet or immersive view from a page returns to that page on the same row. An action that cannot run at the moment says why in one short line instead of doing nothing. On `:radio`, saved stations are reordered with `Alt+↑` and `Alt+↓` so `J` and `K` change the volume in the vi keymap, and `e` renames so `r` cycles repeat in the `vi` and `letters` keymaps. With a live station, the immersive view shows the station name, the announced song and `Live` without an empty progress bar, empty route arrow or empty cover error, and announces the same details to a screen reader. Forward in the history is `Alt + Right` or `Ctrl + I`. Press `?` for all keys of the keymap in use, with their command names.

**Another keymap:**

    :set keymap vi
    :set keymap letters
    :set keymap default

This is chiltuipa's own setting; desktop Chilpa keeps the one it has.

**Stars:** press `*`, then a number from `0` to `5`, to rate the track under the cursor (or the one that plays, when the cursor is not on a track). The line at the bottom asks "0 to 5 stars, Esc cancels" while it waits. `0`, or the number the track already has, clears the rating. Esc cancels; any other key cancels and then does what it always does. This works in all three keymaps. In the letters keymap a lone digit rates too, as a shortcut; in the vi keymap digits are counts ("5j"), so use `*`. The rating is Chilpa's own and is never written into a music file; with ratings turned off in the settings the keys say so and change nothing.

**Change a single key:** not from chiltuipa yet ([#46](https://github.com/chiltuipa/chiltuipa/issues/46)). Two ways that work:

1. Desktop Chilpa's keyboard settings (Chilpa's own feature; it writes `ui.keys.own`, which chiltuipa reads).
2. With chiltuipa and Chilpa closed, edit the line `ui.keys.own` in `~/.config/chilpa/settings.conf`. I set it to the following and `?` then showed `P` for Play / Pause (tested):

        ui.keys.own = {"playback.toggle":"p"}

   Other ids, from Chilpa's code (only the one above was tested): `playback.next`, `playback.prev`, `playback.mute`, `playback.shuffle`, `playback.repeat`, `playback.favorite`, `nav.search`, `ui.queue`, `ui.showShortcuts`, `nav.quit`. Keys are written like `p`, `Space`, `Shift+S`, `Ctrl+q`, `Ctrl+ArrowRight`, `Escape`.

### Works everywhere

These actions work on every page (and in the immersive view over a page), using your own binding from the keymap in use. The only exceptions are typing text, answering an open question, and an unshifted letter or navigation key shown in that page's key line.

| Action | Default | Vi | Letters | Page clashes (page wins) |
| --- | --- | --- | --- | --- |
| Play / pause | `Space` | `Space` | `Space` | `:plugins` Updates (`Space` automatic), `:servers` libraries (`Space` choose), `:radio` List when playing (same stop/start) |
| Next / previous track | `Ctrl+→` / `Ctrl+←` | `Ctrl+→` / `p` | `n` / `p` | none |
| Volume up / down | `Ctrl+↑` / `Ctrl+↓` | `Shift+K` / `Shift+J` | `Shift+K` / `Shift+J` | none |
| Mute / unmute | `m` | `m` | `m` | none |
| Shuffle | `Ctrl+s` | `s` | `s` | in `vi`/`letters`: `:plugins` Installed, `:blacklist`, `:servers`, `:radio` (`s` shown) |
| Repeat | `Ctrl+r` | `r` | `r` | in `vi`/`letters`: `:folders`, `:plugins` Repositories (`r` shown) |
| Like track | `Alt+Shift+B` | `Alt+Shift+B` | `f` | none |
| Seek forward / back | `Ctrl+Shift+→` / `Ctrl+Shift+←` | `Ctrl+Shift+→` / `Ctrl+Shift+←` | `l` / `h` | none |
| Mini player | `Shift+M` | `Shift+M` | `Shift+M` | none (says it is not in the console version) |
| Immersive view | `Shift+I` | `z` | `Shift+I` | in `vi`: `:plugins` Installed/Catalog (`z` ZIP) |
| Close / back | `Esc` | `Esc` | `Esc` | closes the page step or sheet first |
| Queue | `q` | `q` | `q` | none (returns to same row) |
| Lyrics | `Shift+L` | `Shift+L` | `Shift+L` | none (returns to same row) |
| Keys sheet | `?` | `?` | `?` | none (returns to same row) |
| Command line | `:` | `:` | `:` | none |
| New / close tab | `Ctrl+t` / `Ctrl+w` | `Ctrl+t` / `Ctrl+w` | `Ctrl+t` / `Ctrl+w` | none |
| Next / previous tab | `Ctrl+Tab` / `Ctrl+Shift+Tab` | `gt` / `gT` | `Ctrl+Tab` / `Ctrl+Shift+Tab` | none |
| Quit | `Ctrl+q`, `Ctrl+C` twice | `Ctrl+q`, `Ctrl+C` twice | `Ctrl+q`, `Ctrl+C` twice | never overridden |

### The keys, all of them

| Key | What it does |
| --- | --- |
| `j` / `k`, `Down` / `Up` | down / up in a list |
| `PageDown` / `PageUp`, `Home` / `End` | a page down / up, to the top / the bottom |
| `gg` / `G` | to the top / to the bottom |
| `Ctrl+D` / `Ctrl+U` | half a page down / up |
| `Enter`, `Right`, `l` | open the album or artist, play the track |
| `y` | play the playlist, album or artist under the cursor from its first song |
| `h`, `Esc`, `Backspace`, `Left` | back |
| `Alt+Right`, `Ctrl+I` | forward in the history (Ctrl+I is Tab in a terminal without a keyboard protocol) |
| `Tab` / `Shift+Tab` | in a search, to the next / previous group |
| `gt` / `gT` | next / previous tab |
| `/` | search; `n` and `N` go to the next and previous result |
| `Space` | play or pause |
| `a`, `o`, `f` | for the marked track: add to the queue, menu, like |
| `*` then `0` to `5` | rate the track (0 or the same number again clears it; Esc cancels) |
| `R` | [Song Swarm](#song-swarm): 25 songs that fit the one under the cursor, or the one that plays, each with the reason; on its page `X` gives another list and `W` saves it as a playlist |
| `q`, `z` | show the queue, full-screen view |
| `Alt+Up` / `Alt+Down`, `d`, `t`, `u`, `W` | in the queue: move the song, remove it, play it next, undo, save as a playlist |
| `x`, `v`, `C`, `V` | in the queue and in an open playlist: mark songs, copy them, paste them; see [Several songs at once](#several-songs-at-once) |
| `?` | all keys |
| `:` | command line |
| `:q`, `:quit`, `:q!`, `:wq`, `:x`, `ZZ` | close this window and keep the music playing (when nothing plays, no music server is being read and no other window is open, everything ends; `quit_stops_music = on` in `~/.config/chiltuipa/config` makes `:q` end everything again; on macOS and Windows `:q` ends everything and says so) |
| `:qa`, `:qa!`, `:qall`, `:wqa`, `:xa`, `Ctrl+Q`, `Ctrl+C` twice | quit everything: music, player and all windows |
| `:tabclose` or `Ctrl+W` | close the tab |
| `:add ~/Music` | add a folder of music and read it |
| `:info` | page about the track and its album (may ask MusicBrainz over the network) |
| `:folders` or `T` | the folders of the library: look through them, play from them, add, read again, take out |
| `:servers` | add, sync, turn off and remove music servers |
| `:open PATH` or `:open LINK` | play files, a folder or a music link without adding them to the library (also `chiltuipa PATH` on the command line) |
| `:sleep 30`, `:sleep end`, `:sleep off` | stop playing after 30 minutes or at the end of the current track; take it back |
| `:stopafter`, `:stopafter on`, `:stopafter off` | toggle stopping playback after the current track finishes, keeping the queue intact |
| `:loop a`, `:loop b`, `:loop off` | repeat a part of the track |
| `:infinite on`, `:infinite off`, `E` on the Song Swarm page | Chilpa's infinite play: it adds songs like the last one when the queue runs out |
| `:dj` | DJ mode: the songs that follow are mixed into each other ([DJ mode](#dj-mode)) |
| `:skipsilent on` | leave runs of silent filler tracks out of playback |
| `:language`, `:go language` | choose the display language (saves it) |
| `:playlist new NAME RULES` | make a smart playlist from rules (for example `:playlist new "90s" year:1990..1999`) |
| `:keyline off` | hide the line with the keys at the bottom |
| `:mouse off` | leave the mouse to the terminal (`:mouse on` reads it again) |
| `:go settings`, `:outputs`, `:plugins`, `:lyrics` | the pages for the settings, the sound output, the plugins and the words of the song; `Esc` closes them |
| `:theme dark` | the colors of the window: `terminal`, `dark`, `light`, `high-contrast`, `red`, `bunny`, `ribbon`, `turbo`, `chilpa`, a theme of Chilpa, a file of your own, or `none` |
| `:start albums` | the page the program opens on: `home` or `albums` |

**The mouse** ([#1](https://github.com/chiltuipa/chiltuipa/issues/1)): a click on a row puts the cursor there, a second click on it within 0.4 s opens it or plays it (like Enter), the wheel moves the list three rows a notch, a click on a tab opens it, a click on the progress line jumps there. On the settings, outputs and plugins pages a click selects a row, a second click is Enter and the wheel moves; a question is answered with the keys only. A right click on a row or a cover selects it and opens its menu (the one of `o`) at the pointer; a click on an entry runs it, a click outside closes the menu, and the wheel moves through it. The pages for settings, outputs, plugins, servers, folders, the blacklist and radio have no menu at the pointer. Clicks on the lyrics and the buttons of the player are not done yet. Nothing is reachable by mouse only. While the mouse is on, the terminal does not select text as usual; hold Shift (most terminals) or turn the mouse off: `:mouse off` (kept for the next start), `--no-mouse` for one run, or `mouse = off` in `~/.config/chiltuipa/config`. `double_click = 250` in the same file sets the double-click time in milliseconds (100 to 1500). The mouse is switched on only while the window is open and is switched off again when it ends, on Ctrl+C, on SIGTERM, SIGHUP, a stop (SIGTSTP) and a panic.

### Options of the program

`chiltuipa --probe` says what the terminal can show, `--art cells` or `--art off` overrides it, and `NO_COLOR` is respected. Chilpa's messages go to `$XDG_STATE_HOME/chiltuipa/chiltuipa.log` (`~/.local/state/chiltuipa/chiltuipa.log` by default; `$XDG_RUNTIME_DIR` when there is no home).

The rpm and deb version uses Chilpa's own data folder in place, so it shows the same music, queue and resume places as an installed desktop Chilpa, and both can run at the same time. Only the settings are its own copy (tabs, keys, scans, output, language, album order, last folder). Limits: the media keys and the media widget go to the program that started last; if both save the queue, the one that saves last wins; if both renew the same sign-in in the same second, a service may ask you to sign in again.

## The blacklist

Chilpa keeps a list of artists, records and genres it never shows or plays, the same list as in desktop Chilpa; chiltuipa keeps none of its own.

- `B` on an artist or a record blocks it, and unblocks it when it is blocked. `b` does the same for the artist or record whose page is open. Each says what happened and how to undo it.
- `:block genre NAME` and `:unblock genre NAME` do it for a genre (there is no genre list here yet).
- `:blacklist`, or Enter on **Manage** in the settings, opens the page: Left and Right change between artists, records and genres, `/` searches, `u` takes the entry off, `C` takes the whole list off after a question (`y` yes, `n` no), `s` turns the blacklist off and on again without losing what is on it, Esc closes.
- A row that is on the list but that Chilpa still shows (the blacklist is off) says "blocked" or "blocked, list off" in words.
- **A banned artist is never heard** (`:strictban on`, the default). Chilpa itself leaves out only the songs it lists as the artist's; chiltuipa also leaves out a song that names a banned artist as a guest ("feat.", "ft.", a second name after a semicolon, a guest in the title), one that spells the name another way (case, accents, "The"), what waits in a queue made before the ban, what infinite play adds, and the result of a plugin or server. What plays when the ban falls is left, and the next allowed song starts in its place. You are told once, for example "3 songs by a banned artist left out"; a song that is the only one named says so too. `:strictban off` gives it back to Chilpa alone (a plugin's result is asked in both cases). The question is asked of the names a row already carries: no file is read. "A & B" is one name unless Chilpa knows it is two, the album artist and a composer do not count, and a file put into a queue from outside with no artist in its row plays. Records and genres are left to Chilpa as before. With the music in the background (`:detach`) the same holds while a window is open and when it closes; with no window open the player's own infinite play can still add a song that names a banned artist as a guest (see the known limits).

## The command line

### The menu of a row (`o`)

`o` opens the menu of the row under the cursor, on every list that shows it: the search, the lists of records and artists, the artist page, the shelves of the home page, the playlists. The key line says "o menu" on a row that has one, and `o` on a row that has none says so on the line at the bottom.

| Row | Entries |
|---|---|
| song | Play now, Add to queue, Play next, Play later, Add to playlist, Go to album, Go to artist, Information |
| record | Open, Play now, Play next, Play later, Add to queue, Add to playlist, Go to artist, Block this album (Unblock album when it is blocked) |
| artist | Open, Play now (all songs), Song Swarm, Block |
| playlist | Open, Play now, Add to queue, Delete (a playlist of your own; asks first); a smart playlist the same; a list of the week without Delete |
| result of a service | what Chilpa offers for it: Play now, Play next, Play later, Add to queue, Open, and Add to favorites when the service has favorites |

Each entry does what the key of the same name does, through the same checks: a banned or blocked song is left out and the line says so, a music server is asked first, and with a player in the background the songs go to the player. Not every list has every entry: what cannot work on a row is not in its menu.

Type `:`. Tab completes. A short beginning runs the one command that begins so (`:det` is `:detach`, which closes only the window and leaves the music playing, on one Enter); when several begin so they are named and nothing runs. A short beginning of a command that ends the program, blocks, starts or replaces what plays, or switches a stored setting (`:sw` for `:swarm`, `:li` for `:like`) is only completed in the line, and the second Enter runs it. `:help` lists every command; `:help seek` explains one. These ran without an error in my test:

| Command | What it does |
| --- | --- |
| `:play`, `:pause`, `:next`, `:prev` | playback |
| `:seek +10`, `:seek 1:30` | jump |
| `:vol 50`, `:vol +5` | volume; a new profile starts at 100 %, which leaves the samples unchanged, and the volume you set is kept |
| `:mute` | mute or unmute |
| `:sleep 30`, `:sleep end`, `:sleep off` | stop playback after 30 minutes (a day at most), whatever is played until then, or at the end of the current track (same as `:stopafter on`); take it back. The time left shows beside the volume; a network speaker that refuses the stop is told again, and named when it never confirms it; a computer that sleeps itself stops the clock too |
| `:stopafter`, `:stopafter on`, `:stopafter off` | stop playback cleanly after the current track finishes, keep the queue intact, and reset the flag automatically. Shows "Stop after track" beside the volume, announces changes once to screen readers, and works with the background player (`:detach`) |
| `:dj`, `:dj on`, `:dj off` | DJ mode: `:dj` turns it on and opens its page; the song that plays is not disturbed by on or off ([DJ mode](#dj-mode)) |
| `:dj now`, `:dj later`, `:dj other`, `:dj skip` | change now, later or in another way, or leave the next song out |
| `:search night` | search; `/` does the same |
| `:search artist mountain`, `:search song: Mississippi Queen` | words before the text narrow a search: `song` (`track`, `title`), `artist`, `album`, `genre`, `year` or the name of a source, with or without a colon, any case, also together (`artist:mountain mississippi`); the sources are sent the text without them; without a colon a title that begins so ("Song 2") is found too; a slip ("Missippi Queen") is mended once and the page says what it showed; Tab completes the word, and a line under the field names them the first three times |
| `:filter bo` | filter the library; `:filter` alone clears it |
| `:queue save Mine`, `:queue save`, `:queue clear` | save the queue as a playlist (without a name, prompts for one; `W` on the queue page opens the playlist picker); empty the queue, which also stops the song that plays, as "Clear queue" does in Chilpa (to keep the song, take single rows out with `d` on the queue page) |
| `:go album`, `:go artist` | go to the playing track's album or artist |
| `:like` | like the track |
| `:loop a`, `:loop b`, `:loop off` | mark the start and the end (at least two seconds later) of a part to repeat, and let it go; the end is shown to the tenth of a second; another track ends the loop too |
| `:add FOLDER` | add a folder and read it |
| `:open PATH` or `:open LINK` | play files, a folder or a [playlist file](#playlist-files) without adding them to the library, or open an https music link; the same words can be given on the command line (`chiltuipa ~/Music/Album`). What is opened this way takes no stars and goes into no playlist |
| `:folders` | the folders of the library (also the `T` key): look through them, play from them, `a` adds one, `r` reads them all again, `d` takes one out after a question. Your files are never changed |
| `:servers` | add, sync, turn off and remove [music servers](#music-servers) |
| `:playlists` | open the list of playlists, the library's own and those of your servers and plugins (marked with the server's name as you gave it; "read only" when you may not change it). Enter opens one, Enter on a track plays the list from there |
| `:playlists WORDS`, `F` on the list of playlists | find a playlist by its name when there are many: the list is narrowed to the names that hold every word you typed, each at the start of a word of the name (hyphens, spaces and capitals do not matter: `lo fi hip hop` finds "Lo-Fi Hip-Hop Beats"). With `F` the list narrows as you type; Enter keeps the words and puts the cursor on the first playlist, Esc shows all again. The heading says how many show, for example "12 of 340 playlists for "hip hop"", and a screen reader hears that number once for each change. `O` still changes the order of what shows. The search (`/`) finds playlists the same way, in a group "Playlists": your own, the smart ones and those of your servers and plugins, each with the sign of its source; the exact name of a playlist is the best result unless a song or a record has the same name, and Enter opens it |
| `:playlist new NAME` | make an empty playlist (`c` on the list of playlists) |
| `:playlist rename NAME` | rename the open or selected playlist (`e` opens the line with the current name); local playlists can be undone with `u`, server playlists send the rename to the server |
| `Alt+↑` / `Alt+↓`, `d` / `Delete`, `u`, `U` on an open playlist | move the song under the cursor up or down, take it out, undo the last edit of a local playlist, or make it again (`U`), on the page of the playlist that was edited last (only in the playlist's own order; press `O` to return to it if sorted). The same actions are in the `o` menu of the row |
| `:playlist doubles`, `:playlist gone`, `:playlist sort`, `:playlist merge NAME`, `:playlist split NAME` | tidy up the open playlist; see [Tidy up a playlist](#tidy-up-a-playlist) |
| `:playlist import FILE` | make a playlist from a playlist file (`.m3u`, `.m3u8`), or from each one in a folder; `:playlist import! FILE` brings the playlist of that name up to date instead. See [Playlist files](#playlist-files) |
| `:playlist export FILE` | write the open or selected playlist to a file: `.m3u8` (added when you give no ending) or `.m3u`, and also `.xspf` and `.json`. It writes over no file and into no music folder of the library unless you say `:playlist export! FILE` |
| `:playlist add` | choose a playlist for the track or record under the cursor (`P`, or "Add to playlist" in the track menu); type to narrow the list, or type a new name to make one |
| `O` on the list of playlists, or on an open playlist | go to the next order: for the list name, last changed (newest first, a playlist without a date at the end and says so), most songs, most played, where it comes from; for the songs of one playlist its own order, newest added first, title, artist, album, length. The order is written on the page and kept: the list's in Chilpa's settings, a playlist's by Chilpa itself, so the desktop shows the same. The playlist is never changed by it, and playing follows the order shown. One limit: when a list is sorted, its songs go to the player as the songs shown, and Chilpa does not count that as a play of the playlist |
| Smart playlists | A smart playlist is a snapshot while it is open: what is added or changed in the library or in Chilpa's window shows after the page is opened again. Chilpa's smart playlists stand in the list under "Smart playlists", marked "smart playlist". Enter opens one with its rules in words (they are edited in Chilpa's window, not here). On its page or its row: `A` or `:playlist queue` adds it to the queue, `:playlist play` plays it, `W` or `:playlist freeze` keeps the songs as they are now as a playlist of their own, `D` deletes it after one question |
| `:playlist play`, `:playlist delete` | play the open or selected playlist (a server that does not answer is named and nothing changes; the queue stays); delete one of your own after one question (`D`, then `y`; on the page of an open playlist `D` deletes that playlist, never the track under the cursor). A server's or plugin's playlist is not deleted from here |
| `:info` | a page about the track under the cursor (or the one that plays) and its album; opening it may ask MusicBrainz and other text sources over the network, in the background |
| `:swarm words`, `:swarm`, `:swarm playing`, `:swarm 50`, `:swarm again`, `:swarm on`, `:swarm off`, `:swarm similar on`, `:swarm save` | [Song Swarm](#song-swarm): songs that fit the one under the cursor, or the playing song from any page (`playing`), 25 or the number you give (`R`); another list; infinite play on or off; save it as a playlist. `:mix` is the same command |
| `:set KEY VALUE` | change a setting |
| `:keyline off` | hide the line with the keys |
| `:mouse off` | leave the mouse to the terminal, to select text |
| `:outputs`, `:plugins`, `:lyrics`, `:lyrics follow` | open the page for the sound output, the plugins, the words of the song; follow the sung line again |
| `:theme high-contrast` | the colours of the window |
| `:enter play` | Enter plays a playlist or a record from its first song, Right opens it; `:enter open` (default) makes Enter open |
| `:start albums` | open the program on the albums, or `home` |
| `:intro`, `:intro NAME` | play the first-start cover animation again, or a named older one |
| `:boss`, `Alt+B` | show a classic 1980s spreadsheet screen while music keeps playing (`Alt+B`, `Esc`, `q`, or `:boss` returns) |
| `:skipsilent on` | leave runs of silent filler tracks (`[silence]`, under ten seconds) out of playback; they are one folded line on a record's page that Enter opens; it applies only when a track is started on a record's page, not when a whole record is played |
| `:detach` (or `:headless`) | leave the music playing (or paused) in the background and give the shell its prompt back; see [Music in the background](#music-in-the-background) |
| `:q` | close this window and keep the music playing (ends everything when nothing plays, no music server is being read and no other window is open; `:tabclose` or `Ctrl+W` closes a tab) |
| `:qa` | end everything: music, player and all windows |

**Lyrics:** `:lyrics` opens the words of the playing song and follows the sung line. Resizing the window fits the lines again to the new width. Scrolling timed lyrics by hand (`j`, `k`, arrows, `Ctrl+D`, `Ctrl+U`, `PgDn`, `PgUp`, `Home`, `End`, `gg`, `G`) stops following (`ui.lyrics.follow`; it starts with desktop Chilpa's value and is then kept in chiltuipa's own settings) and keeps your place across line changes and resizes; a new song starts at the top and still does not follow until you press `f` (when your keymap does not give `f` to another action) or run `:lyrics follow`. `:lyrics reject` and `:lyrics source` ask for other lyrics.

The options of the program itself (`chiltuipa --help`) are also in the manual page, `man chiltuipa`, and bash, zsh and fish complete them with the Tab key. The rpm and the deb install both. With the plain archive print them yourself, for example for bash:

    mkdir -p ~/.local/share/bash-completion/completions ~/.local/share/man/man1
    chiltuipa --completion bash > ~/.local/share/bash-completion/completions/chiltuipa
    chiltuipa --man > ~/.local/share/man/man1/chiltuipa.1

### Several songs at once

On an open playlist, `x` marks the song under the cursor and goes on to the next; `x` on a marked song takes its mark away. `v` marks everything from the last mark to the cursor. A `*` stands before each marked song, and `Esc` takes all marks away before it goes back a page.

| Key | With marked songs |
|---|---|
| `Alt+↑` / `Alt+↓` | move them one place up or down as one block; songs that stand apart come together first |
| `H` | move them right after the song under the cursor |
| `d` / `Delete` | take them out |
| `C` | copy them (without marks: the song under the cursor) |
| `V` | paste what was copied after the song under the cursor, in this playlist or another |
| `P` | add them to a playlist you choose |
| `u`, `U` | undo, and make the change again; a new change ends what `U` could bring back |

In the queue `x`, `v`, `C` and `P` do the same, and `V` pastes at the end of the queue; moving and removing is for one song at a time there.

What to know:

- Moving and taking out work only in the playlist's own order (`O`).
- On a playlist of a music server each change is sent as one, shows once the server has taken it, and has no undo here. Pasted songs go to its end, only songs of that server are taken, and songs it already has are left out.
- When another program changed the playlist since the page was read, the page is read again and nothing is changed.
- A song that the library does not hold can stand in a playlist once; the line says when one was already there.
- In very long playlists one change is limited, because Chilpa writes the whole playlist for each song that moves alone (with 10,000 songs, about 100 such songs; a block that moves past a few others counts only those few). The line says so.

### Tidy up a playlist

These work on the open playlist. What they change is undone with `u`.

| Command | What it does |
|---|---|
| `:playlist doubles` | marks every song that stands in the playlist further up already; `d` takes the marked ones out, and where it cannot, the line only says how many are marked |
| `:playlist gone` | lists the songs whose files are no longer on this computer, with their places, and marks them; `d` takes them out |
| `:playlist sort` | keeps the order that is shown: choose one with `O` (title, artist, album and so on), then this makes it the playlist's own |
| `:playlist merge NAME` | adds the songs of another playlist at the end, without those that are there; the other playlist stays as it is. Capital letters count only when two names differ in nothing else |
| `:playlist split NAME` | moves the marked songs, or all from the cursor to the end, into a new playlist |

What to know:

- A double is the same file twice. The same recording from two albums is two songs, and both stay.
- `gone` looks at the disk itself, so it needs no new reading of the folders, and songs of a folder you took out of the library are not gone while their files are there. Of a track in a disc image or a cue sheet it looks for the image or the sheet.
- While a disk or a network folder is not connected, its files are not found and all its songs count as gone: connect it first. A file that is there but cannot be read is not gone. When a network folder does not answer for 30 seconds, the line says so and nothing is marked; the window can be used meanwhile.
- Songs of a music server or a plugin are never listed.
- `u` after a split brings the songs back and leaves the new playlist too.
- `sort` and `split` are for your own playlists. In those of a music server `doubles` marks only: when a marked song stays in the playlist once, take its doubles out one at a time.
- A playlist of more than about 1,000 songs may be too long for `sort`, and the line says so. Mark all its songs in the order shown (`x` on the first, `v` on the last), copy them with `C` and paste them with `V` into a new playlist.

### Playlist files

`:playlist import ~/lists/evening.m3u8` makes a playlist from a playlist file (`.m3u` or `.m3u8`). Its name is the one the file gives itself, else the name of the file. From the shell the same is

    chiltuipa --import-playlist ~/lists/*.m3u8

which prints the result of each file and leaves (exit code 1 when a file gave no playlist). A folder stands for the playlist files right in it, up to 100 and 8 MB together; a page then says what became of each.

Each song is looked for in three ways: by its path, also relative to the playlist file; then by the artist and title the file gives, when the length is not more than ten seconds apart; then by its title (the one the file gives, or the name of the song's file) and the folder it is in, when that folder is the artist or the album. A song that has gone from its path is looked for in the other two ways, so one you moved is found at its new place. When two songs fit and nothing says which is meant ("1. Allegro" and "3. Allegro" for a file "Allegro"), none is taken and the song is listed as not found. So a list from another computer, or one for songs that are now on your music server, works too. A song file that is on your disk but not in the library is taken as well.

The line at the bottom says how many were found, for example "Imported evening: 92 of 100 songs found", and a page lists the others with their place in the file. An address in the file (a web radio, a share of another computer) is listed and never opened. Files over 8 MB or with more than 10,000 songs are refused. A second import of the same file makes a second playlist, "evening (2)", and changes nothing in the first.

`:playlist import! ~/lists/evening.m3u8` brings the playlist up to date instead: your own playlist with that name gets the songs of the file, in the order of the file, also when you had changed it by hand. Songs that the file does not have, or that are not found now, go out; the line says how many, and `u` on the page of the playlist brings all back. So you can export a playlist, change the file in an editor and read it in again. When there is no playlist with that name it is made; when there are two, or no song was found, nothing is changed.

`:open ~/lists/evening.m3u8` (or `chiltuipa ~/lists/evening.m3u8`) plays the songs of a playlist file in their order and keeps no playlist. Songs are found in the same ways, and those that are not are listed.

`:playlist export ~/lists/evening.m3u8` writes the open playlist, or the one under the cursor. The songs are written relative to the file when they lie in its folder or below it, else with their full path. Songs that are no files on this computer, such as those of a music server, cannot stand in such a file; the line says how many were left out. A file that ends in `.xspf` or `.json` keeps them by artist and title. Nothing is written over a file that is there, or into a music folder of the library, unless you say `:playlist export! FILE`.

## Song Swarm

Put the cursor on a song and press `R` (or type `:swarm`): you get 25 songs of your library that fit it, each with the reason in words, for example "Similar to Miles Davis (your music server)" or "Same genre (Hard Bop)". On a record, an artist or a playlist it starts from the first song there; anywhere else from the song that plays. `:swarm playing` starts from the song that plays on any page; `:swarm 50` makes a longer list, up to 100 songs.

| Key on its page | What it does |
| --- | --- |
| Enter | play from this song, the list as the queue |
| `X` or `:swarm again` | another list from the same song; songs of the lists before are left out until too few are left; going back shows the list before |
| `E`, `:swarm on` or `:swarm off` | switch infinite play on or off, see below |
| `W` or `:swarm save` | save it as a playlist: a name is typed already, change it or press Enter |
| `:swarm similar on` or `off` | ask who sounds like the artist, see below |

The other keys work as on every list: `P` adds the song to a playlist, `o` opens its menu, `*` and a digit rate it. `:mix` is the same command.

Each list asks the library for the songs that can fit; the keys work meanwhile. For the list nothing leaves your computer, but `E` (and `:infinite on`) switches Chilpa's infinite play on, and that may ask your music server (see Infinite play below): genres, years, records shared by artists, composers, your favorites and your ratings decide. The rules are in [more-like-this.md](more-like-this.md).

Infinite play is Chilpa's own: when two songs are left, Chilpa adds up to 25 like the last one of the queue. It is one switch, for every queue, also one of opened files. At first it is set as in desktop Chilpa; from then on each program keeps its own, and it stays as you left it after a restart. Chilpa chooses these songs, not Song Swarm: it asks the music server of the last song, then its own analysis of the sound. So with it on, a song from a music server is named to that server; with a library of files only, nothing leaves your computer for this. The desktop Chilpa asks Last.fm in between, through its own online service; chiltuipa [keeps away from that](#what-chiltuipa-does-not-ask-online). In a library that was never analysed it may find nothing. It adds nothing while repeat is on.

A song comes in because its artist sounds like that of your song, because an exact genre fits, or because you or an album put the two artists together. "Rock" alone is no reason in the first pass, nor is the year of a reissue. When too few fit under those rules, Song Swarm widens step by step (shared genre, neighbouring genres, your playlists and plays, more by the same artist) and says so on the line, counting copies of the same recording once. Fit goes before length: no song comes in for its decade alone or to fill a place, so a list can have fewer than 25 songs. Then one sentence says why (also when more songs fit and only the limit for each artist and album keeps them out), and what helps: a genre tag when the song has none, or `:swarm similar on`. A song without a genre goes by the other albums of its artist, by similar artists and by the guests on its record. Two artists with one name are told apart by their genres.

Who sounds alike is read from what Chilpa keeps of its artist pages. Many libraries have little of that at first: `:swarm similar on` lets Chilpa ask. Then the names of the song's artist and of up to five artists like it go to your music server and MusicBrainz; it is off until you switch it on. The first list may take up to 8 seconds then. More in [the written rules](more-like-this.md).

What the blacklist of Chilpa hides is in no Song Swarm. A list stays as it is, also while a music server syncs, until you ask for another one; only songs that are gone from the library or that you block are taken out of it.

What it cannot do yet: songs you heard in the last hours are not left out, because Chilpa does not tell chiltuipa when a song was played. What you played together is not used. It takes songs from your library only, servers included, not from streaming services. A list follows the genres the tags name. Songs tagged only "Rock" or "Alternative" get other songs of these broad genres, or a short list: a blues song by a garage rock band does not lead to blues without similar artists, and with them only as far as the answer goes (no real answer was tested in the tests).

### Play a kind of music without end

Say what you want in words, in the shell or in the window:

    chiltuipa --play "90s alt rock"
    :play 90s alt rock

The words are matched against your library: decades (like `90s` or `1990s`) and years (like `1994`) filter by release year, genres and genre aliases (like `alt rock` or `hip hop`) match genres, and remaining words narrow by artist, album or title. For example, `"90s alt rock"` plays Alternative Rock from the 1990s, and `"90s"` plays music from the 1990s.

With several words, the genre is taken out and the rest has to be in the genre, the album or the title: "hip hop christmas" is hip hop with Christmas in its genre, album or title. Christmas words find Christmas music in July as well; no date is looked at.

A playlist counts too. When all your words stand in the name of a playlist (Chilpa's own, one imported from a file, or one from a server; hyphens, spaces and case do not matter, only whole words do: "cosyfi" is "Cosy-Fi", "love" is not "Lovely"), its songs are the theme or join it. The order of meanings is simple: a playlist whose name is exactly your words wins and plays alone, because you named it yourself. Otherwise the genre with the words, and the playlists whose names hold all of them, are one theme, each song once. This is what finds music that is tagged "Electronic" or "Miscellaneous" but sits in a playlist called "Cosy-Fi Hip Hop Snow". One line says it, for example `Playlist "Cosy-Fi Hip Hop Snow": 92 songs`. The playlist is never changed; songs you add to it later join at the next round; what Chilpa's blacklist hides is not played. Playlist files (.m3u, .m3u8) are not read by Chilpa 0.1.6, which only writes them; a music server that reads them (Navidrome does, from the music folder) shows them as its playlists, and those count here.

One line says what was understood and how much there is, for example `Hip-Hop + "christmas": 43 songs, 2 h 51 min, without end`, and the music starts. Screen reader mode speaks that line. The words are kept as one of Chilpa's smart playlists named `Play: hip hop christmas` (the same words use the same one; Chilpa's window shows it, and a list you made yourself is never changed). It plays without end and stays on the theme: every song once in a mixed order, then a new order; music you add later joins. Chilpa's blacklist counts. Chilpa gives out at most 5,000 songs of a smart playlist, picked at random: of a larger theme the line says how many songs there are and not how long they play, and a new pick is read when the 5,000 were played.

| What the words are | What happens |
| --- | --- |
| exactly one song, one album or one artist | a Song Swarm from it (see above) |
| several things at once ("queen": an album and a song) | one line asks, `Which one? 1 album ... 2 song ...`; a number chooses, any other key leaves it |
| nothing | nothing starts; the nearest genres are named; the shell gets the exit status 3 |
| fewer than fifteen songs of the words (no playlist) | they play once, in a mixed order, and a Song Swarm from the last of them goes on without end; the line says so: `"christmas": 7 songs, then a Song Swarm from "Song"` (a round of fewer than fifteen songs is under an hour; the same hour again is no theme) |
| a playlist of fewer than about 20 songs | the line says "They repeat soon" |
| a genre and words, and no song has both | the words alone play, never the whole genre, because the words say what you want and the genre only a class; the line says so: `Nothing is both Hip-Hop and "christmas". Playing "christmas": 496 songs`. With fewer than fifteen songs the line is `Nothing is both Rock and "christmas". Playing it: 4 songs, then a Song Swarm`. Only when the words have no song either, nothing starts and the shell gets the exit status 3 |
| `--swarm "words"` or `:swarm words` | always a Song Swarm without end: from the one song, album or artist the words name, else from the best matching song (title and artist typed together, in any order, count); the line says from what, for example `Song Swarm from the song "Ball and Biscuit" by The White Stripes`; nothing fits: nothing starts, exit status 3. `--play` and `--swarm` together are an error |
| something is playing already | the new list takes over, no second player starts |

If a music server is still reading its playlists when the shell starts `--play`, it waits for them for five seconds at most and says so in one line, because its playlists count as well as Chilpa's own.

A long name in the line is shortened to fit 80 columns, never the end of the sentence. The Song Swarm goes on in lists of 25, each another variation, and repeats no song while others that fit are left (it remembers the last 3,000). It is refilled by the window. When the window leaves and the music stays (`:q`, `:detach`, a closed terminal), it queues about 24 hours at once, at most 500 songs, by the same rules (a Song Swarm gets its next lists, as many as fit), and says so: "... with about 24 hours of music left." A window that comes back finds the theme again and goes on from there; nothing is doubled and nothing starts anew. The player itself does not refill: after the queued day the music ends, until a window is open again. When a Song Swarm finds nothing new that fits, the words' own songs go round again in a new order (a Song Swarm from one song goes back to the songs it played longest ago) and the line says so; the music is never silent.

Playing stops being endless when you play a song of your own: the next song that is not from the theme ends it. A file whose name looks like an option stays a file: write `chiltuipa -- --play`. Loudness is not changed by it; the even loudness for mixes needs a call Chilpa does not offer yet. 

## Music in the background

Type `:q` (or `:wq`, `:x`, `ZZ`, `:detach`, `:headless`) while music plays and the window closes, the shell gets its prompt back and the music goes on without a gap: the process that plays is the same one, only its window goes, and leaving the music on no longer keeps an ssh connection open. The shell prints one line: chiltuipa is still running in the background, how to open it again and how to stop it. Two ways end it: open `chiltuipa` and run `:qa`, or run `chiltuipa player --stop`. Start `chiltuipa` again and it finds the player and shows a window of it, with the queue, the place in the song and the volume as they are; no option is needed. `chiltuipa player --status` says from any shell whether a player runs and what it plays.

`:q`, `:wq`, `:x` and `ZZ` close only this window while music plays or another window is open (so `:q` in a second window never stops the first). When nothing plays (paused or stopped), no music server is being read and no other window is open, `:q` ends everything and saves the queue and the place. While a music server is being read, `:q` leaves that to the player, which ends by itself 30 minutes after it is done (see [Music servers](#music-servers)). `:qa`, `Ctrl+Q` and `Ctrl+C` twice always end everything: music, player and all windows. `:detach` and `:headless` stay as they are and also leave a paused player waiting. Put `quit_stops_music = on` in `~/.config/chiltuipa/config` to make `:q` end everything again. A closed terminal or a lost connection in a player window is no `:q`: the music goes on. The queue and the place are saved when the player ends, and a player with no window and nothing playing ends by itself after 30 minutes.

In a window of the player you start songs, records and playlists of a service (a plugin such as Qobuz or Spotify) as you do in an ordinary window: Enter on a song in the search or on a record's or playlist's page, and the queue keys of your own songs to queue it. The player loads the plugin itself, plays the song and the list that follows it, and keeps playing when the window is gone; if the service cannot play a song the window says "Skipped ..." and what plays goes on. The player must be of the same version (`:restart`).

### Control from the shell and status bars

On Linux you can start playback headless and control the running player directly from any terminal or over SSH without opening the TUI window:

    chiltuipa headless --play "90s alt rock" --output "Sonos Move"
    chiltuipa headless --stop
    chiltuipa toggle
    chiltuipa next
    chiltuipa previous
    chiltuipa seek +30
    chiltuipa volume -5
    chiltuipa queue add ~/Music/song.flac
    chiltuipa swarm "ball and biscuit"
    chiltuipa playlist new "90s Rock" --rules 'year:1990..1999' --play
    chiltuipa status
    chiltuipa status --json
    chiltuipa status --format '{artist} - {title}' --watch

Both `chiltuipa headless` and `chiltuipa --headless` work. If you pass `--output NAME`, it matches both local outputs and discovered network speakers by name and refuses to start if nothing or more than one output matches. `headless` plays files, folders, `--play`, `--swarm` and `--radio`; it does not open music links, and says so with exit code 2. When the music you asked for does not start, `headless`, `swarm` and `playlist new --play` print the reason on stderr, stop a player they started themselves and exit with code 1. If you have a file named like a command (such as `status`), pass `chiltuipa -- status` to open the file instead.

`status --watch` waits for player events without polling and prints a line whenever the output changes, so status bars can read it directly:

Waybar module example (`~/.config/waybar/config`):

    "custom/music": {
      "exec": "chiltuipa status --format '{state}: {artist} - {title}' --watch",
      "escape": true,
      "on-click": "chiltuipa toggle",
      "on-scroll-up": "chiltuipa volume +5",
      "on-scroll-down": "chiltuipa volume -5"
    }

tmux status bar example (`~/.tmux.conf`):

    set -g status-right '#(chiltuipa status --format "{artist} - {title}" 2>/dev/null)'

When the player that runs is of another build than the window (after an update, say), the window connects anyway and says so; `:restart` saves, ends it, starts the player of this build and goes on at the same place, playing again only if it played. When the player is of another major version of the protocol, `chiltuipa` says on the plain terminal which version runs and asks `[y/N]`: "no" leaves the music alone and the program ends; "yes" ends that player (its queue and place are saved) and starts this one.

Unless the window was started with `--keep-playing`: then `:q` leaves the player running even when nothing plays. When `quit_stops_music = on` is set, it wins over `--keep-playing` and `:q` ends everything. `:detach` leaves it on in either case, playing or paused; the line in the shell says which. A player that has no window and does not play ends by itself after 30 minutes, after saving its queue and place; `chiltuipa` starts it again where it was.

`chiltuipa --keep-playing` (or `background_player = on` in the configuration) starts every window that way from the beginning, so that closing a terminal does not stop the music. If `:q` cannot leave the music playing, it closes the window, stops the music and prints the reason on the terminal; if `:detach` cannot make the player (for example the private runtime folder is missing) the window says why and stays open.
If the player hangs (it is stopped, or stuck inside the sound engine), the window notices within a few seconds: it asks the player every 2 seconds, and when one question has stood unanswered for 5 seconds it says "The player does not answer. End it and start it again? [y/N]" on a line of its own, whole and with the keys even in 80 columns, with the cursor on it (what the answer does is told here, not on the line: the queue and the place come back from the last save, and nothing plays by itself). `n` (or Esc or Enter) leaves the player alone and the question comes back after 60 seconds or on a key a few seconds later; when the player answers again the question goes away by itself. `y` ends the old process (it is asked to save first, then told to end, and ended for good after about seven seconds) and starts a new player with the queue and the place of the last save; nothing plays by itself. A new `chiltuipa` beside a stopped player asks the same on the plain terminal, and `chiltuipa player --stop` ends it without a question. A window that was itself stopped (Ctrl+Z, sleep) does not count that time against the player.


The music ends with your login. The player asks logind (the system's login service) every 10 seconds; when you have no session left that is not closing, it saves the queue and the place and ends, as at `chiltuipa player --stop`. Another session of yours that is still open (a second seat, an ssh login, tmux inside one) keeps it, and a locked, switched-away or sleeping session counts as open. Where there is no logind, no system bus or an error, it does not end by itself on this account (it still ends when its runtime folder goes). If the music is to outlive the login, run `loginctl enable-linger`: it tells the system to keep your user manager running after your last session, and the player stays then, also with nobody logged in, until you end it with `chiltuipa player --stop` or `loginctl disable-linger` and a new login; it is off by default. Leaving the music in the background works on Linux only; elsewhere `:detach`, `--keep-playing`, `chiltuipa player` and `:q` while playing all say so and the music stops when the window closes.

What a window of the player cannot do yet: it does not show the words of a song (the lyrics page says so), from the search page it plays the songs of your library, also those synced from a music server (they are library songs), and the songs and records of a streaming service whose plugin the player has loaded and enabled (it starts them itself, the window only names them), but other hits that are not in the library, radio for one, say "Not yet while the music plays in the background", it does not set the A-B loop, it does not switch infinite play (the window says so), and the other entries of the menu of a queue row than play, remove and move say the same sentence. A key that has nothing to act on, such as next when nothing plays, does nothing. The player tells its window which version of Chilpa's library it works with. A window of another version, or of a player that does not say, never opens or upgrades the library beside it: on the plain terminal it says so and asks `[y/N]`, "no" leaves the music and the library as they are, "yes" ends the player (queue and place are saved) and starts this one; `chiltuipa --upgrade-library` asks the same before it touches the library. A queue edit is sent and shown when the player has answered; while it waits, another edit says so. Settings of the sound path (`audio.*`, gapless, normalize) go to the player; the player takes no other setting from a window. `:detach` in a window that already is a window of a player only closes the window, and `:q` there closes the window while music plays or another window is open and prints one line when something plays; `:qa` ends the player too.

## Covers in your terminal, tmux and ssh

chiltuipa asks your terminal what it can show and picks the best way. `chiltuipa --probe` prints what it found. `--art kitty`, `--art iterm`, `--art sixel`, `--art cells` or `--art off` forces one way.

When an artist is selected in Search or Artists, chiltuipa shows the picture you chose in Chilpa, an artist photo (looked up only after the cursor rests on the artist, asking MusicBrainz, Wikidata and Wikimedia Commons with only the artist name; nothing is sent while offline mode `integrations.offline` is on or `integrations.musicbrainz.enabled` is off), or the cover of their most played or largest credited album (non-compilations first).

| Terminal | What is drawn | Seen working |
| --- | --- | --- |
| kitty | kitty protocol, full resolution | yes, also inside tmux (the [terminal check](test-plan.d/terminal-check.md) saw the covers in place, 0 screen clears) |
| xterm (sixel) | sixel, full resolution; inside tmux block characters ([#310](https://github.com/chiltuipa/chiltuipa/issues/310)) | yes (terminal check, started with `-ti vt340`) |
| foot | sixel, full resolution; inside tmux block characters ([#310](https://github.com/chiltuipa/chiltuipa/issues/310)) | yes (terminal check, headless) |
| Xfce Terminal (VTE 0.84) | block characters in 24-bit colour | yes (terminal check); GNOME Terminal, Ptyxis and other VTE: not tested |
| iTerm2, WezTerm | iTerm2 protocol | should work (same protocol) |
| others | sixel or kitty if they answer, else block characters | should work where the terminal implements that protocol |

**tmux:** pictures work in kitty inside tmux; chiltuipa turns tmux's `allow-passthrough` on for its pane. Other terminals inside tmux get the block characters, so the covers stay in their place; `--art sixel` or `--art iterm` still forces pictures. **ssh:** the answer from your terminal travels with the session, so the same picture is chosen. When `SSH_CONNECTION` is set, chiltuipa enables kitty compression to pack picture data (tested at the option-selection level).

`NO_COLOR=1 chiltuipa` shows no colour.

Seen working with: kitty 0.48.2 (also inside tmux 3.8), xterm 411 (as VT340), and VTE 0.84 in Xfce's terminal on VTE 0.84.3. Terminals without a picture protocol draw the cover with coloured characters.

VTE 0.84.1 has no picture protocol: its sixel handler is empty, `vte_terminal_set_enable_sixel` does nothing, the getter always returns false, and its device attributes do not list sixel. Inside tmux, `ratatui-image` turns `allow-passthrough` on for the pane.

![The home page of chiltuipa in kitty after ":theme red": shelves of covers with the headings, the tab, the chosen tile and the progress line in red.](chiltuipa-kitty-home.webp)

*The red theme (`:theme red`) in kitty.*

## Problems

### The shell shows a generic icon or no name

GNOME finds the name and the icon of the media widget and the lock screen through the desktop file `io.github.chiltuipa.Chiltuipa.desktop`, so it must be installed. The rpm, deb and Flatpak packages install it; the plain archive and a build from source do not. After installing one by hand, copy the desktop file to `~/.local/share/applications` and the icon to `~/.local/share/icons/hicolor/scalable/apps` (both from `packaging/desktop`), then start chiltuipa again.

### The AppImage does not start

- `fuse: failed to exec fusermount` or `dlopen(): error loading libfuse.so.2`: the system has no FUSE. Start it with `./chiltuipa-VERSION-x86_64.AppImage --appimage-extract-and-run` (or `export APPIMAGE_EXTRACT_AND_RUN=1`).
- `chiltuipa cannot start: this system lacks libasound.so.2 ...`: the sound libraries are the system's, not the image's. The message names the packages to install for your system.
- Plugins as separate programs do not start: install `bubblewrap` (the sandbox is the system's `/usr/bin/bwrap`) and check that user namespaces are allowed.

### Running next to desktop Chilpa

chiltuipa and desktop Chilpa can run at the same time, open or in the tray. chiltuipa does not ask Chilpa to quit and never shows its window. Both work on Chilpa's own data folder, used in place: the library, plugins, sign-ins, servers, covers, and the queue and resume places are the same files, so what one does the other sees. Only the settings are chiltuipa's own copy under `~/.local/share/chiltuipa/profile/config` (Flatpak: inside `~/.var/app/io.github.chiltuipa.Chiltuipa`): Chilpa's, except the tabs and keys, the scan settings (a scan that Chilpa scheduled is not started from here), and what chiltuipa saves itself (output, language, album order, last folder).

Limits: the media keys and the media widget (the MPRIS name) go to the program started last, and the other one loses them (the name is requested with zbus's default flags, which allow replacement; seen with Chilpa 0.1.5 on a private bus in both start orders, nothing crashed); if both save the queue or the resume places, the last to save wins; if both programs renew the same sign-in in the same second, a service may ask you to sign in again. A second chiltuipa on the same profile says "Chiltuipa is already running in another terminal. Close it there with :qa." and ends (an older build, which still asks the session bus, says "Chilpa is already open" instead: update every chiltuipa).

If Chilpa's library is from an older Chilpa than this chiltuipa needs (before Chilpa 0.1.7, library version 76), chiltuipa does not start and says so, and nothing is changed. Two ways on: start the desktop Chilpa 0.1.7 or newer once, it updates the library itself; or run `chiltuipa --upgrade-library`, which tells where the copy of the library will lie (`library.db.before-upgrade`, beside `library.db`), asks first, refuses while Chilpa runs, and ends with "Start chiltuipa again." after Chilpa's own upgrade. An older desktop Chilpa (before 0.1.7) refuses an upgraded library and asks to update; to go back to it, close Chilpa and put the copy in place of `library.db`. A library from a newer Chilpa than this chiltuipa knows is never written to: the message says to update chiltuipa.

### "chiltuipa needs a terminal"

Run it in a terminal window, not from a script or a pipe. `chiltuipa --outputs`, `--version`, `--help`, `--man` and `--completion` work without one.

### No sound

1. `chiltuipa --outputs`: is your device there? If only `system:default` is listed, nothing else was found.
2. Does another program play? If not, the sound server is the problem.
3. Choose the output: `chiltuipa --output system:default` goes back to the system's choice.
4. `:set audio.exclusive false`: with exclusive on, another program may hold the card.
5. The sound may stop when you move it to a Bluetooth headset while playing; press Space to go on ([#35](https://github.com/chiltuipa/chiltuipa/issues/35), reported).
6. Look in the [log](#the-log).

### No covers, or wrong colours

Run `chiltuipa --probe`. If it says `no art`, pictures are off: you gave `--art off`, or `NO_COLOR` is set, or `TERM` is `dumb` or a `vt` terminal. Otherwise try `--art cells`. A track without a cover in its file shows "no cover" (tested). If the colours are wrong, `NO_COLOR=1` takes them away; setting `COLORTERM=truecolor` helps terminals that do not say they have 24-bit colour. `:theme` chooses other colours (see [Change a setting](#change-a-setting)).

### Plugin results do not play

- The plugin is a streaming plugin and you have an older version than 0.1.176: update; streaming plugins play from 0.1.176 on ([#33](https://github.com/chiltuipa/chiltuipa/issues/33)).
- The plugin shows nothing at all: it is probably not approved. See [Plugins](#plugins).

### A compilation shows as many albums with one song each

Your music server found no album artist and no compilation flag in the files, so it made one album for each song's artist (Navidrome 0.66 does this). chiltuipa joins such albums into one, "Various Artists", in the album list, on its page and in a search, when they share title, year and folder, have different artists and their song numbers fill the gaps, and the list holds every part of the compilation (a filter or the albums of one artist show the parts as they are). To find them chiltuipa reads the songs of albums that share a title and a year and have at least three different artists, once after start and after each library change, in small slices between two screen updates: the album list is there at once, and each compilation joins in as it becomes known, with the cursor staying on the album it was on. A search made before that reading has ended shows the parts it does not know yet; search again a moment later. There is no limit on the size of the library; a group whose albums claim more than 20,000 songs is a name and not a compilation. The lasting cure is in the files: tag every song of the compilation with `ALBUMARTIST=Various Artists` and `COMPILATION=1`, then scan again.

### The log

Chilpa's messages go to the log file named in [Where is everything stored?](#where-is-everything-stored). **New messages are added at the end of the file** (it is private to you, mode 0600, in a folder only you can use), so delete it when it grows. A folder made for the log is private to you (0700), and one of yours that others could write to is tightened to 0700. The file must be a regular file of yours; a link, a pipe, a device or somebody else's file is refused. On macOS the log is `~/Library/Logs/chiltuipa/chiltuipa.log`, on Windows `%LOCALAPPDATA%\chiltuipa\chiltuipa.log` (with `XDG_STATE_HOME` set, the place above); a relative value of the variables that name these places is not used. On Windows "private to you" is an access list with your account alone, on the file and on the default log's folder, and every reparse point (a symbolic link, a junction, also a cloud placeholder) counts as a link. If the log cannot be opened this way, or there is no state or runtime folder of your own, chiltuipa exits with code 1 and says why; it never logs to the temporary folder. `chiltuipa --log some.log` writes it elsewhere; there only the file itself is checked (not the folders on the way to it), so choose a folder only you can write to.

### What to put into a report

Open an issue at <https://github.com/chiltuipa/chiltuipa/issues> with:

- the output of `chiltuipa --version`, and `chiltuipa --probe` run in the same terminal;
- how you installed it (rpm, deb, Flatpak, archive) and your system and sound server;
- the keys you pressed, and what you expected;
- the log, copied before you restarted. Look through it first; it can contain the names of your folders and servers.

### I have the old Flatpak (before 0.2.0)

The Flatpak has a new application ID, `io.github.chiltuipa.Chiltuipa` (it was `io.github.aclater.Chiltuipa`), because the project moves into its own GitHub organisation; an ID cannot be changed later without making it another application. To switch, install the new bundle and remove the old one:

    flatpak uninstall --user io.github.aclater.Chiltuipa

Without `--delete-data` this leaves the old profile, `~/.var/app/io.github.aclater.Chiltuipa`, in place, with your settings, library and queue. The new Flatpak starts with a fresh profile; nothing is moved for you. To take the old one over, close both and copy it once:

    cp -a ~/.var/app/io.github.aclater.Chiltuipa/. ~/.var/app/io.github.chiltuipa.Chiltuipa/

(The profile folder is named by Flatpak after the ID.) The rpm and deb keep the same package name, so an update replaces the old one and the settings in `~/.config` and `~/.local/share` do not move. The command is still `chiltuipa`.

## Back up

Close chiltuipa and desktop Chilpa, then:

    tar czf chilpa-backup.tar.gz -C ~ .config/chilpa .local/share/chilpa .config/chiltuipa

If you use only the Flatpak:

    tar czf chilpa-backup.tar.gz -C ~ .var/app/io.github.chiltuipa.Chiltuipa

Stored passwords are not in the archive (they are in the system's key store). The library can be made again by adding your folders; what you cannot make again is the listening history, ratings, queue and approvals, which are in the archive.

Restore (backup, removal and restore were tested with the rpm): unpack in the same place with `tar xzf chilpa-backup.tar.gz -C ~` while the programs are closed.

## Remove everything

Remove the program:

    sudo dnf remove chiltuipa
    sudo apt remove chiltuipa
    flatpak uninstall --user io.github.chiltuipa.Chiltuipa
    brew uninstall chiltuipa
    sudo rm /usr/local/bin/chiltuipa

(each for its own system; the last one is for macOS without Homebrew). Removing the package leaves your setup in place; I checked this with the rpm. To remove the setup too, close everything and run:

    rm -r ~/.config/chilpa ~/.config/chiltuipa ~/.local/share/chilpa ~/.cache/chilpa ~/.local/state/chiltuipa

**This also removes the setup of desktop Chilpa**, if you use it with the same profile: library, settings, plugins, servers. Make a [backup](#back-up) first if in doubt. Passwords of music servers stay in the system's key store; delete them there with your key manager (for example "Passwords and Keys" in GNOME).

Flatpak, program and profile together:

    flatpak uninstall --user --delete-data io.github.chiltuipa.Chiltuipa

(Checked by `packaging/prove-flatpak.sh`: without `--delete-data` the profile folder stays; with `--delete-data` it is removed.)

## With a screen reader

Chiltuipa has a screen reader mode. On a desktop it turns itself on when a screen reader is running (Orca, or any reader the desktop reports), also when the reader is started later; it then says "Screen reader mode is on".

Over ssh and on a text console no desktop can report a reader. Turn the mode on yourself, in one of three ways:

- for one run: `chiltuipa --screen-reader on`
- for a shell: `export CHILTUIPA_SCREEN_READER=on`
- for good: the line `screen_reader = on` in `~/.config/chiltuipa/config`

`off` keeps it off, `auto` is the default. The option counts before the variable, and the variable before the file.

In this mode the source of a search result is always its name at the end of the row, whatever `:source` says; if you hear pictures or single letters before the titles, the mode is off: use one of the three ways above.

In this mode:

- Lines, bars, boxes, signs and covers are not drawn. "Playing", "Paused", "Favorite" and "3 stars" are words.
- After each key the last lines of the window hold one sentence: the row you are on, "End of list" or "Start of list", the message or the error, what plays, the new volume. It is spoken once.
- The cursor of the terminal is on the row you are on, or on that sentence.
- A long list turns page by page and does not scroll line by line. The playing time is the one at your last key, so nothing is spoken while you press nothing.

First steps: Down and Up, or `j` and `k`, move; Enter opens or plays; Esc goes back; Space pauses; `a` adds to the queue and `q` opens it; `/` searches; `*` and then `0` to `5` rates a song; `g t` goes to the next tab; `?` lists all keys; `:q` closes the window and leaves chiltuipa running in the background; `Ctrl+Q` or `:qa` quits everything. The pages are opened with `:go settings`, `:outputs`, `:plugins` and `:lyrics`.

### Which terminals work with Orca

Only terminals that hand their text to the desktop's accessibility service (AT-SPI) can be read by Orca. What is known, and how:

- **Xfce Terminal** (VTE): tested, with Orca 51 in the machine test ([screen reader bench](screen-reader-bench.md)). GNOME Terminal and Ptyxis also use VTE and should work the same way.
- **Ghostty**: the Linux (GTK) version has a first step: the change "gtk: implement GtkAccessibleText for the terminal surface" ([pull request 13779](https://github.com/ghostty-org/ghostty/pull/13779), merged on 30 November 2026) lets Orca read the visible text and the cursor (GTK 4.14 or newer; two of the calls need GTK 4.16). The release v1.4.0, made on 27 October 2026, is older than that change.
- **Alacritty**: its maintainers wrote in 2022 that it does not support screen readers ([issue 5933](https://github.com/alacritty/alacritty/issues/5933), about Windows); in April 2024 one of them said AccessKit might be added later, behind a feature or option. Nothing later found.
- **kitty, foot, xterm**: no statement of their projects was found that they give their text to AT-SPI. Treat them as not working until you or their documentation say otherwise.

Chiltuipa is built to be usable without seeing colours, with the keyboard alone and with a screen reader, as part of every feature and not as an extra at the end. It is tested with Orca; WCAG 2.1 AA (which also covers Section 508) is the measure where it fits a terminal. Everything works from the keyboard alone, in three sets of keys, and without any colour (`NO_COLOR`), which a test checks. A machine test runs a real screen reader, Orca, on every page and checks what is spoken ([screen reader bench](screen-reader-bench.md)); what is known to be missing is in the [known limits](known-limits.md#screen-readers).

Only Orca in one terminal (VTE) was tested; braille displays and other screen readers were not. If you use one of these with a screen reader, please say what happened [in the accessibility issue](https://github.com/chiltuipa/chiltuipa/issues/26).

## DJ mode

`:dj` turns DJ mode on and opens its page. The song that plays goes on untouched; the songs behind it in the queue are mixed into each other, each change chosen for its two songs: a blend with the beats together in which the bass changes over once, also when one song is up to 5 % faster, a clean cut, an echo and a drop, or the next song on the last hit. `:dj off`, or `o` on the page, turns it off: the song that plays goes on to its end, and then the songs that have not played yet follow in the order they had before, with the same samples as without DJ mode.

- **The order.** The next song is the one with the nearest tempo among the next eight, so the tempo moves in small steps. Songs of one album that stand one behind the other stay together and in their order, and are joined as on the record.
- **The tempo.** For a blend the next song is played up to 5 % faster or slower, at its own pitch, so that its beats fall on those of the song before. When that one is gone it goes back to its own speed within 16 seconds, and from there on you hear its own samples, apart from the loudness. Half and double the tempo fit too.
- **Plain where it is not sure.** When the beats of a song are not certain the change is a short fade or a plain join. A song it cannot read, one longer than 20 minutes, a song of a music server and a DSD file are played as they are, and the mix begins again behind them.
- **Loudness.** The songs are made as loud as the one the set began with, and never louder than they are. An album keeps its own differences.
- **The page.** `:dj` or `:go dj` shows what plays, what comes next, when the change comes, what it is and why it was chosen. Esc closes the page, and DJ mode goes on.

  | Key | Command | What it does |
  | --- | --- | --- |
  | `o` | `:dj on`, `:dj off` | DJ mode on or off |
  | `c` | `:dj now` | changes to the next song in a few seconds, as soon as the change is written |
  | `w` | `:dj later` | looks for a later place for the change |
  | `a` | `:dj other` | takes another kind of change; each press leaves out one more kind |
  | `x` | `:dj skip` | takes the next song out of the queue; the one behind it comes instead |

  What was ready stays until the new change is there, so the music goes on whatever you press. Only a song you leave out goes at once. When nothing else fits, the page says so and the change stays as it was.
- **The key for the next song.** While DJ mode is on, the next key, the media key and the buttons of any window change into the next song as `c` does, and chiltuipa says so at once with the name of the song. Pressed again before the change, the key goes over at once. The back key takes it back: the song that plays begins again and goes on to its end. When the song is nearly over, the change that is ready comes by itself. When no change can be there within about six seconds, or the songs cannot be mixed, the song that plays fades out within a few seconds and the next one begins.
- **What you see.** Title, cover, place and media keys are those of the song you hear, and beside the volume stands what comes next. The line about the sound says that DJ mode changed it. Queue, favourites and ratings work on your songs, not on the mixed files. A song you choose in the queue starts at its own beginning, without one.
- **The window may go.** After `:q` the player in the background mixes on, and `:dj off` in any window of it ends it.
- **The disk.** Each mixed song is written into the cache folder before it plays (about 10 MB for a minute of CD sound, twice to three times that for finer sound or lossy files) and deleted after it. Two or three songs are there at a time, and none when DJ mode is off.

It needs the DJ models below for blends, cuts and echoes. Without them every change is a plain one, and DJ mode says so once. It works with one thread beside the player. What it cannot do yet is in the [known limits](known-limits.md#dj-mode).

## DJ models

This repository prepares chiltuipa's packages to carry the DJ models so that DJ mode can play without a download after installation:

- On rpm and deb systems the models are placed in the separate `chiltuipa-dj-models` package. `chiltuipa` recommends it so it installs by default once a repository carries it. COPR does not build `chiltuipa-dj-models` yet (it stays off until a model release asset is published); when installing a future release's downloaded `.deb` or `.rpm` file directly, pass its `chiltuipa-dj-models` file on the same install command.
- On Arch, AppImage, Flatpak and Homebrew the packages are wired to carry the models inside or beside the program (including `share/chiltuipa/models/` beside the unpacked plain Linux archive). The macOS and Windows downloads do not carry them yet.

The default set holds the beat model (`small0.ckpt`, ~8.1 MiB), the voice model (`frame_mn10_strong_1.pt`, ~14.8 MiB) and the four-part voice separator (`scformer-4stem-8s-int8.onnx`, ~47.2 MiB, optimized by `scripts/convert-scformer.py`; repeatability is verified from an already-exported fp32 ONNX, and from-checkpoint export checks the same pinned SHA-256). For computers with little memory, the Spleeter two-part separator (`spleeter-2stems-f16.bin`, ~37.5 MiB) replaces SC-Former (its converter script `scripts/convert-spleeter.py` comes with pull request #526).

The lookup crate checks `CHILTUIPA_MODELS_DIR` first, then the package data folder (`/usr/share/chiltuipa/models` on Linux, `<prefix>/share/chiltuipa/models` on macOS and in Flatpak or AppImage, `%ProgramData%\chiltuipa\models` on Windows), then `<exe_dir>/share/chiltuipa/models` (for the unpacked plain Linux archive), and finally `models/` beside the program. Its missing-model message returns one plain sentence naming `chiltuipa-dj-models`. `:dj` uses the beat model and the voice model; the separators wait for changes that lift a voice out of a song. No published release asset holds the models yet, so for now they have to be put into one of these folders by hand.
