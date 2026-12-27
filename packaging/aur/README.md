# chiltuipa-bin for the AUR

`PKGBUILD` and `.SRCINFO` make the Arch package `chiltuipa-bin` from the release archive
`chiltuipa-VERSION-x86_64-linux.tar.gz` (the program built on glibc 2.34, not built again on the user's machine).
It depends on `openssl-3`: Arch's own `openssl` is version 4 and has no `libssl.so.3`.

The files in the repository are the template: `pkgver=0.4.0` and `sha256sums=('SKIP')`.
`update.sh` writes the version and the real checksum of the newest release (read from GitHub, no download) and makes `.SRCINFO` again in an Arch container.

Checked (`packaging/aur/test.sh`, then `packaging/prove.sh aur docker.io/library/archlinux`): `makepkg` as a normal user, `namcap` on the PKGBUILD and the package (the three remaining remarks are in the pull request), `pacman -U`, start in tmux, play to a file, `pacman -Rns`, nothing left.

## Publishing (needs an account of the owner; nothing here does it)

1. Make an account on <https://aur.archlinux.org/register> and add an SSH public key under "My Account".
2. After the release is published, run `packaging/aur/update.sh` in this repository, then `git clone ssh://aur@aur.archlinux.org/chiltuipa-bin.git` (an empty repository the first time) and copy `PKGBUILD` and `.SRCINFO` from `packaging/aur/` into it.
3. In that clone: `git add PKGBUILD .SRCINFO`, `git commit -m "chiltuipa-bin 0.4.0"` and `git push origin HEAD:master`.

Every later release is the same two steps 2 and 3 with the new version.
