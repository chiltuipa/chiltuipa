order: 303
risk: The Arch package does not build, fails namcap, does not install, start or remove cleanly
test: makepkg as a normal user and namcap on PKGBUILD and package in an Arch container; then pacman -U, start in tmux, play to a file, pacman -Rns, nothing left
where: `packaging/aur/test.sh` and `packaging/prove.sh aur docker.io/library/archlinux`, run by hand before a release
state: partial: exists as scripts, not a CI gate; the package is not published (needs an AUR account of the owner)
