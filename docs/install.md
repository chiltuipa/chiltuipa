# Install, system by system

One line to copy for each system. The names are those of release 0.5.1; the newest is always on the [install page](https://chiltuipa.com/install/) (its checksums come from the release, and so do the file names). Fedora installs from COPR and macOS from Homebrew, both of which follow each release a little later. The Linux files are x86_64, the macOS file is for Apple silicon; all files are on the [releases page](https://github.com/chiltuipa/chiltuipa/releases/latest) with `SHA256SUMS`. The right column says what was tested; "not tested" means exactly that.

After installing, four ways begin when there is no music yet: add a folder (`chiltuipa --add ~/Music`, then `chiltuipa`, or `a` on the first page), connect a music server (`s` or `:servers`), add a service or another plugin (`p` or `:plugins`), play a radio (`r` or `:radio`). Chilpa does not have to be installed.

The commands that start with `curl` below download a file and need nothing else; check it with `sha256sum -c SHA256SUMS` in the same folder (after downloading `SHA256SUMS` too). Nothing here pipes a download into a shell.

Memory: about 200 MB in use; 1 GB is recommended as the minimum.

| System | What to run | Tested |
| --- | --- | --- |
| Fedora 44, Fedora 45 | `sudo dnf copr enable aclater/chiltuipa` and `sudo dnf install chiltuipa` (the COPR follows every release and also carries `chiltuipa-dj-models`, installed through `Recommends`) | yes, Fedora 44 and 45 containers (the COPR rpm has its own proof) |
| Debian 12, Debian 13, Ubuntu 24.04 | `curl -fLO https://github.com/chiltuipa/chiltuipa/releases/download/v0.5.1/chiltuipa_0.5.1-1_amd64.deb` and `chiltuipa-dj-models_0.5.1-1_all.deb` (once published with DJ models), then `sudo apt install ./chiltuipa_0.5.1-1_amd64.deb ./chiltuipa-dj-models_0.5.1-1_all.deb` | yes, containers |
| Linux Mint 22 | the same deb (Mint 22 is Ubuntu 24.04 underneath) | yes, the Mint 22 container image |
| Ubuntu 22.04, Linux Mint 21 | `https://github.com/chiltuipa/chiltuipa/releases/download/v0.5.1/chiltuipa_0.5.1-1_ubuntu22.04_amd64.deb` and `chiltuipa-dj-models_0.5.1-1_all.deb`, then `sudo apt install ./FILE ./chiltuipa-dj-models_0.5.1-1_all.deb`. The plain deb is refused there (PipeWire 0.3.48, SQLite 3.37; the program needs 0.3.50 and 3.38); this one brings its own two libraries in /usr/lib/chiltuipa | Ubuntu 22.04 and Mint 21 container images |
| RHEL 10, AlmaLinux 10, Rocky Linux 10 | `https://github.com/chiltuipa/chiltuipa/releases/download/v0.5.1/chiltuipa-0.5.1-1.generic.x86_64.rpm` and `chiltuipa-dj-models-0.5.1-1.noarch.rpm`, then `sudo dnf install ./FILE ./chiltuipa-dj-models-0.5.1-1.noarch.rpm` | AlmaLinux 10 and Rocky 10 containers |
| RHEL 9, AlmaLinux 9, Rocky Linux 9 | `https://github.com/chiltuipa/chiltuipa/releases/download/v0.5.1/chiltuipa-0.5.1-1.rhel9.x86_64.rpm` and `chiltuipa-dj-models-0.5.1-1.noarch.rpm`, then `sudo dnf install ./FILE ./chiltuipa-dj-models-0.5.1-1.noarch.rpm`. Their SQLite is 3.34; this one brings its own in /usr/lib/chiltuipa | AlmaLinux 9 and Rocky 9 containers |
| openSUSE Leap 15.6, Tumbleweed | `https://github.com/chiltuipa/chiltuipa/releases/download/v0.5.1/chiltuipa-0.5.1-1.generic.x86_64.rpm` and `chiltuipa-dj-models-0.5.1-1.noarch.rpm`, then `sudo zypper install --allow-unsigned-rpm ./FILE ./chiltuipa-dj-models-0.5.1-1.noarch.rpm` | containers |
| Arch Linux, Manjaro | `https://github.com/chiltuipa/chiltuipa/releases/download/v0.5.1/chiltuipa-bin-0.5.1-1-x86_64.pkg.tar.zst`, then `sudo pacman -U ./FILE`. The AUR package `chiltuipa-bin` follows once it is published, see [packaging/aur](../packaging/aur/README.md) | Arch and Manjaro container images (pacman -U) |
| **If nothing above fits** | | |
| Any x86_64 Linux: AppImage | `https://github.com/chiltuipa/chiltuipa/releases/download/v0.5.1/chiltuipa-0.5.1-x86_64.AppImage`, `chmod +x`, run it. Without FUSE: add `--appimage-extract-and-run`. About 28 MB | every system above in extract-and-run mode; through FUSE on Ubuntu 22.04, Debian 12, Leap 15.6, Arch and Fedora 45 only |
| Any Linux with Flatpak | `flatpak install --user ./io.github.chiltuipa.Chiltuipa-0.5.1.x86_64.flatpak` and `flatpak run io.github.chiltuipa.Chiltuipa` | Fedora container (prove-flatpak.sh); not Flathub |
| Any Linux, the archive | unpack `chiltuipa-0.5.1-x86_64-linux.tar.gz`, install the libraries of your system ([the plain archive](#the-plain-archive)), run `./chiltuipa` | Debian, Ubuntu, Fedora, RHEL 10, Rocky 10, openSUSE and Arch |
| **macOS and Windows** | | |
| macOS 15 or newer, Apple silicon | Homebrew: `brew install chiltuipa/tap/chiltuipa`. Without Homebrew: `curl -fLO https://github.com/chiltuipa/chiltuipa/releases/download/v0.5.1/chiltuipa-0.5.1-macos-arm64.tar.gz`, `tar -xzf chiltuipa-0.5.1-macos-arm64.tar.gz`, `sudo install -m 755 chiltuipa/chiltuipa /usr/local/bin/chiltuipa`. Signed and notarised by Apple | GitHub's macOS machines, there with Homebrew too (install, `brew test`, signature); the plain file on an M-series MacBook with its speakers |
| Windows 11, x86_64 | `curl.exe -fLO https://github.com/chiltuipa/chiltuipa/releases/download/v0.5.1/chiltuipa-0.5.1-windows-x86_64.zip`, `tar -xf chiltuipa-0.5.1-windows-x86_64.zip`, run `.\chiltuipa\chiltuipa.exe` in Windows Terminal | GitHub's Windows machines |

The libraries inside the AppImage (SQLite, OpenSSL 3 as a fallback, a PipeWire client library as a fallback) get security fixes only with our releases, not with your system's updates.

Updating the plain archive over an older one is harmless: the folder inside carries the version, so the old folder is not touched; delete it when you no longer need it. Updating the deb from 0.3.0 to a newer version is proved in packaging/proof/upgrade.sh (see the pull request); the newer deb needs SQLite 3.38 and PipeWire 0.3.50, which Debian 12 and newer have.

After installing: `chiltuipa --add ~/Music` once, then `chiltuipa`. The [guide](guide.md) has the rest. To update, use your system's tool (Fedora: `sudo dnf update`), install the newer file the same way, or run AppImageUpdate on the AppImage; Homebrew: `brew update && brew upgrade chiltuipa`. To remove: `sudo dnf remove chiltuipa`, `sudo apt purge chiltuipa`, `flatpak uninstall io.github.chiltuipa.Chiltuipa`, delete the AppImage, `brew uninstall chiltuipa` or `sudo rm /usr/local/bin/chiltuipa` on macOS, or delete the folder on Windows; your library stays, see [Remove everything](guide.md#remove-everything).

How the deb, the archive and the AppImage are built, and the lowest system each needs, is in [releasing](releasing.md#the-oldest-system).

## Libraries that come with a package

The packages for Ubuntu 22.04 / Linux Mint 21 and for RHEL, AlmaLinux and Rocky 9 carry a SQLite (and the first also a PipeWire client library, used only when the system's is older than 0.3.50) in `/usr/lib/chiltuipa`. They are found through the small script `/usr/bin/chiltuipa` and used by chiltuipa only; no library of the system is replaced. They get security fixes **only with our releases**, not with the updates of your system. The same holds for the libraries inside the AppImage.

## Beta

Release candidates and builds between releases are in a second COPR repository for Fedora 44 and 45. To try it: `sudo dnf copr enable aclater/chiltuipa-beta` and `sudo dnf upgrade --refresh chiltuipa`. To go back to the releases: `sudo dnf copr disable aclater/chiltuipa-beta` and `sudo dnf distro-sync chiltuipa`.

## The rpm brings the package source

The Fedora rpm of a release (the file on the release page and the COPR build alike) installs the COPR repository file `/etc/yum.repos.d/_copr:copr.fedorainfracloud.org:aclater:chiltuipa.repo`, the same file `sudo dnf copr enable aclater/chiltuipa` writes, so that updates come with your system's. `sudo dnf copr disable aclater/chiltuipa` switches it off, and the choice stays over updates (it is a configuration file the package does not overwrite). Removing the package removes the file. The rpms for RHEL, openSUSE and the others bring no such file: COPR has no proved target for them yet.

## Names and profiles

The package is called `chiltuipa` and the program `chiltuipa`. It owns no file of the Chilpa packages and does not conflict with them.

The Flatpak is started with `flatpak run io.github.chiltuipa.Chiltuipa`. It has its own profile (`~/.var/app/io.github.chiltuipa.Chiltuipa`), separate from an installed desktop Chilpa, so it does not share the library, queue or settings with it. The rpm and deb use Chilpa's own profile (below).

## The AppImage

`chiltuipa-0.5.1-x86_64.AppImage` is one file, about 28 MB, for any x86_64 Linux with glibc 2.34 or newer. It is the same program as the deb and the archive, plus what differs between systems:

- **It starts in the terminal you call it from** (`./chiltuipa-0.5.1-x86_64.AppImage`, with the arguments you give it), and its menu entry has `Terminal=true`. It does not put a menu entry in your menu by itself; AppImageLauncher or Gear Lever can.
- **Without FUSE** (a container, a system without `fusermount`): `./chiltuipa-0.5.1-x86_64.AppImage --appimage-extract-and-run`, or set `APPIMAGE_EXTRACT_AND_RUN=1`. It unpacks to a temporary folder for each start.
- **Sound is your system's**: ALSA, PulseAudio and PipeWire client libraries, and D-Bus, are taken from the system, because they talk to its sound server. If one is missing, the AppImage says which and how to install it for your system (exit status 127) and does not start. A system whose PipeWire is older than 0.3.50 (Ubuntu 22.04, Mint 21) uses the PipeWire client library in the image; **SQLite** is always the image's own (3.55: RHEL 9 and Ubuntu 22.04 have 3.34 and 3.37, too old), and **OpenSSL 3** is used only when the system has none.
- **Plugins** that run as separate programs use the system's `/usr/bin/bwrap` (package `bubblewrap`), as everywhere else; the image does not carry a sandbox of its own. Without `bubblewrap`, or on a system that forbids user namespaces, those plugins do not start; the rest works.
- **Update**: the file knows where its newer versions are (GitHub releases, zsync). `appimageupdatetool chiltuipa-0.5.1-x86_64.AppImage` or AppImageUpdate downloads only the changed parts. Release candidates are not offered.
- **Remove**: delete the file. Your library and settings are kept (see the guide).

## The plain archive

`chiltuipa-0.5.1-x86_64-linux.tar.gz` holds the program, the README, the licence texts and a `share` folder with the manual page, completions, menu entry, icons and appstream data (the AUR package copies them). It is built on AlmaLinux 9 (the same file as in the deb), so it needs glibc 2.34 or newer (RHEL, AlmaLinux and Rocky 9 and 10, Debian 12 and 13, Ubuntu 24.04, openSUSE Leap 15.6 and Tumbleweed, Arch), PipeWire 0.3.50 or newer, and these libraries (sonames): `libssl.so.3` and `libcrypto.so.3` (OpenSSL 3), `libpulse.so.0`, `libpulse-simple.so.0`, `libpipewire-0.3.so.0`, `libasound.so.2`, `libdbus-1.so.3`, `libsqlite3.so.0` and `libgcc_s.so.1`. The packages that hold them: Fedora 45 `sudo dnf install alsa-lib dbus-libs pipewire-libs pulseaudio-libs sqlite-libs openssl3-libs`; Fedora 44, RHEL, AlmaLinux and Rocky `sudo dnf install alsa-lib dbus-libs pipewire-libs pulseaudio-libs sqlite-libs openssl-libs`; Debian 12 and Ubuntu 22.04 `sudo apt install libasound2 libdbus-1-3 libpipewire-0.3-0 libpulse0 libsqlite3-0 libssl3`; Debian 13 and Ubuntu 24.04 the same with `libasound2t64`, `libpipewire-0.3-0t64` and `libssl3t64`; openSUSE `sudo zypper install libasound2 libdbus-1-3 libpipewire-0_3-0 libpulse0 libsqlite3-0 libopenssl3`; Arch `sudo pacman -S alsa-lib dbus libpipewire libpulse sqlite openssl-3` (Arch's `openssl` is version 4). **Ubuntu 22.04 and Linux Mint 21 have PipeWire 0.3.48**, which lacks `pw_stream_get_time_n`: the archive stops with `undefined symbol`, and the deb refuses to install. Use the Flatpak or the AppImage there. RHEL, AlmaLinux and Rocky 9 have SQLite 3.34: the program starts but shows an empty library, so use the AppImage there. Which systems it was tested on is in [releasing](releasing.md#the-oldest-system).

## Flatpak permissions

Flatpak permissions, each with its reason:

| Permission | Why |
| --- | --- |
| `--socket=pulseaudio` | sound through the session's PulseAudio-compatible socket |
| `--filesystem=xdg-run/pipewire-0:ro` | PipeWire's own socket, which Chilpa's PipeWire output connects to |
| `--device=all` | the sound cards in `/dev/snd` for the direct ALSA output; this also allows the graphics device nodes, which a terminal program does not use |
| `--share=network` | music servers, radio and the streaming plugins are reached over the network |
| `--own-name=org.freedesktop.ReserveDevice1.*` | Chilpa's exclusive mode asks the session bus for the sound card's reservation name |
| `--filesystem=xdg-music:ro` | the music folder, read only; other folders need an override such as `flatpak override --user --filesystem=/path/to/folder:ro io.github.chiltuipa.Chiltuipa` |

No home directory. Besides Flatpak's defaults, the only session bus name is the sound card reservation. The network permission and the reservation name are the ones Chilpa's own Flatpak has (Chilpa notes that Flathub refuses the reservation name, so a build for Flathub would leave that one out); its window, display, Discord and tray permissions are left out.
