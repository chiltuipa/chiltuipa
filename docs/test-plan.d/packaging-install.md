order: 300
risk: A package does not install, run or remove cleanly
test: Install, run and remove proofs in fresh containers of Debian 12 and 13, Ubuntu 22.04 (the deb must refuse) and 24.04, AlmaLinux and Rocky 9 and 10, openSUSE Leap 15.6 and Tumbleweed, Arch and Fedora 44 and 45 (the deb on the Debian family, the archive on all); the Flatpak
where: `packaging/proof/prove.sh` and `packaging/prove-flatpak.sh`, run by hand before a release
state: partial: exist as scripts, not yet a CI gate ([releasing](https://github.com/chiltuipa/chiltuipa/blob/main/docs/releasing.md))
