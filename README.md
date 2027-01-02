<img src="packaging/desktop/icons/64.png" width="64" height="64" alt="Chiltuipa's icon: a prompt sign and a wasp made of level bars">

# chiltuipa

<p>
  <a href="https://github.com/chiltuipa/chiltuipa/releases"><img src="https://img.shields.io/github/v/release/chiltuipa/chiltuipa?style=for-the-badge&color=0b0b0b&labelColor=333" alt="Release" /></a>
  <a href="https://github.com/chiltuipa/chiltuipa/releases"><img src="https://img.shields.io/github/downloads/chiltuipa/chiltuipa/total?style=for-the-badge&color=0b0b0b&labelColor=333" alt="Total downloads" /></a>
  <a href="https://github.com/chiltuipa/chiltuipa/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/chiltuipa/chiltuipa/ci.yml?branch=main&style=for-the-badge&label=CI&labelColor=333" alt="CI status" /></a>
  <a href="https://github.com/chiltuipa/chiltuipa/releases"><img src="https://img.shields.io/badge/platforms-Linux%20%7C%20macOS%20%7C%20Windows-0b0b0b?style=for-the-badge&labelColor=333" alt="Platforms: Linux, macOS and Windows" /></a>
  <a href="https://www.rust-lang.org"><img src="https://img.shields.io/badge/Rust-1.96-0b0b0b?style=for-the-badge&logo=rust&labelColor=333" alt="Rust 1.96" /></a>
</p>

*chil-TWEE-pah*: the name is Chilpa with a tui inside.

**A music player for your terminal, and headless: your library, your music servers and your plugins, with vi keys and real album covers.**

**Headless:** `:q` (while music plays), `:headless` or `:detach` closes the window; chiltuipa keeps running in the background with the music. `chiltuipa` opens it again, with the song, the queue and the position; `:qa`, `Ctrl+Q` or `Ctrl+C` twice ends everything. More in the guide: [Music in the background](docs/guide.md#music-in-the-background). (Linux; macOS and Windows: [#328](https://github.com/chiltuipa/chiltuipa/issues/328).)

chiltuipa is a music player for your terminal. It runs on its own and nothing else has to be installed; if [Chilpa](https://github.com/vicrodh/chilpa) is installed, your library and settings are already there.

![The home page of chiltuipa in the kitty terminal, in the red theme: three shelves of covers, Discover (Sade, Mudhoney, Crowded House, Pink Floyd, Dinosaur Jr., David Bowie), Recently played (N.W.A, The White Stripes, Miles Davis, Led Zeppelin, Michael Jackson, A Tribe Called Quest, Prince) and Recently added (Ry Cooder, Santana, Roger Waters, Pharoah Sanders, Ray Charles), each tile with title and artist, and the player bar with "Straight Outta Compton" by N.W.A.](docs/chiltuipa-kitty-home.webp)

![A Song Swarm started from "Check the Rhime" by A Tribe Called Quest: 25 hip hop songs by DJ Jazzy Jeff, Jurassic 5, Cypress Hill, Common, the Beastie Boys, N.W.A, the Fugees and others, each with the reason it fits, and the large cover of the chosen song on the right.](docs/chiltuipa-kitty-swarm.webp)

![The album page of The Low End Theory by A Tribe Called Quest: fourteen songs with format and length on the left, the large cover on the right, and the player bar below with "Excursions", its format and the sound path.](docs/chiltuipa-kitty.webp)

![The search page for "blue": artists (Blue Cheer, The Moody Blues, Blue Öyster Cult), songs with "All songs (100)" below them, then albums, each row with the library sign, and on the right the large cover of the chosen song, B.B. King In London.](docs/chiltuipa-kitty-search.webp)

The pictures use `:theme red`.

## What it does

- **Home** with shelves of covers and Discover; **search** that puts the best result first and shows where each result comes from.
- **Sources:** your own library, music servers, streaming services through plugins, and built-in internet radio (`:radio`, `--radio`); `:plugins` installs, approves, configures, signs into, and updates plugins directly in the terminal.
- **Sound:** a track is sent on unchanged where the output supports it, and the outputs page marks those outputs `bit-perfect`. Sound cards, converters (DACs), exclusive use and native DSD are the work of [Chilpa](https://github.com/vicrodh/chilpa)'s sound engine, which chiltuipa uses unchanged.
- **Blocking artists**, so they are never heard, and **Song Swarm**: 25 songs that fit the one under the cursor, each with the reason.
- **Playlists, ratings, lyrics, a sleep timer**, and covers in the terminal (kitty, sixel, or coloured blocks).
- **A screen reader** (tested with Orca) and **the mouse**; everything also works from the keyboard alone and without colour.

## Install

**One page for every system, always the newest release: <https://chiltuipa.com/install/>.**

Fedora 44 and 45 (x86_64) use the COPR repository, so `sudo dnf update` keeps chiltuipa current:

    sudo dnf copr enable aclater/chiltuipa
    sudo dnf install chiltuipa

macOS installs with Homebrew or from the signed archive. The other systems have a package made for them on the [release page](https://github.com/chiltuipa/chiltuipa/releases/latest). Check every downloaded file with `SHA256SUMS`; Homebrew does that itself:

| System | File |
| --- | --- |
| Debian 12, 13, Ubuntu 24.04, Linux Mint 22 | `.deb`, `sudo apt install ./FILE` |
| Ubuntu 22.04, Linux Mint 21 | the `ubuntu22.04` `.deb` |
| RHEL, AlmaLinux, Rocky 10 and 9 | `.rpm` (the `rhel9` one for 9), `sudo dnf install ./FILE` |
| openSUSE Leap, Tumbleweed | `.rpm`, `sudo zypper install --allow-unsigned-rpm ./FILE` |
| Arch Linux, Manjaro | `.pkg.tar.zst`, `sudo pacman -U ./FILE` |
| macOS 15 or newer (Apple silicon) | `brew install chiltuipa/tap/chiltuipa`, or `macos-arm64.tar.gz`; signed and notarised by Apple |
| Windows 11 | `windows-x86_64.zip`, unpack and run `chiltuipa.exe` in Windows Terminal |

If no Linux package fits there are an AppImage, a Flatpak file and a plain archive (x86_64). The exact file names, the details of each and the Flatpak permissions are in [docs/install.md](docs/install.md).

**Update warning:** if you also use the desktop Chilpa, read "[Update](docs/guide.md#update)" in the guide first. Since 0.5.2 chiltuipa works on the library of Chilpa 0.1.7 (version 76); an older library is raised once, with a copy kept; update Chilpa and chiltuipa together.

After the install line, four ways begin when there is no music yet. Nothing else has to be installed.

1. Add a folder: `chiltuipa --add ~/Music` once (Flatpak: `flatpak run io.github.chiltuipa.Chiltuipa --add ~/Music`), then `chiltuipa`. On the first page, `a` opens the folders.
2. Connect a music server: on the first page, `s` (or `:servers`).
3. Add a service or another plugin: on the first page, `p` (or `:plugins`).
4. Play a radio: on the first page, `r` (or `:radio`).

## First steps

1. `/` and a word to search; `Enter` opens a result, and on a track it plays.
2. `j` and `k` move, `h` or `Esc` goes back, `Space` pauses.
3. `o` opens the menu with everything you can do with the row under the cursor; `R` makes a Song Swarm; `?` shows all keys; `:` is the command line.
4. `:q` closes the window and leaves the music playing (`:qa` or `Ctrl+Q` ends everything); `:detach` leaves even paused music waiting.

All keys, the mouse and the options are in the [guide](docs/guide.md#the-keys-all-of-them).

## More

[User guide](docs/guide.md) · [Install](docs/install.md) · [Roadmap](docs/roadmap.md) · [Building and testing](docs/building.md) · [Contributing](CONTRIBUTING.md) · [Changelog](CHANGELOG.md) · [Report a problem](https://github.com/chiltuipa/chiltuipa/issues)

Chiltuipa is built with AI agents; [docs/models.md](docs/models.md) lists which model did what.

Thanks to Chilpa, whose copyright line is kept in `LICENSE`: MIT, as Chilpa's. Built on Chilpa's `chilpa-api` and `chilpa-i18n`, against Chilpa commit `3ed7f193` (the one pinned in `scripts/setup.sh`; how to build is in [docs/building.md](docs/building.md)). Every package also carries the licences of the Rust crates in the program (`THIRD-PARTY-LICENSES.txt`).
