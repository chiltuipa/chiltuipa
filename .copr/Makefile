# The COPR source rpm. COPR runs "make -f .copr/Makefile srpm outdir=... spec=..." in a
# clone of this repository (package type SCM, build srpm with make_srpm, spec path
# packaging/rpm/chiltuipa.spec).
#
# Version scheme, in rpm order (packaging/version.sh makes it, in this one place):
#   0.1.0-2            the first package, which users have installed
#   0.1.0^20261224.150.gfa78d967-1   the first COPR builds, before this scheme
#   0.1.N-1            every build: N is the number of commits of the history of the commit that is
#                      built; it rises with each change. A release is the build of the
#                      commit tagged v0.1.N, so the COPR rpm and the release page have the same version.
#   0.M.P~rcN-1, 0.M.P-1, 0.M.P.N-1   release candidates, releases (0.2.0, 0.2.1, ...), builds after a release (see docs/releasing.md)
#
# Installs git, tar and rpmbuild (the make_srpm chroot has none of them), and needs the full history of the clone for the commit count.

root := $(abspath $(dir $(lastword $(MAKEFILE_LIST)))/..)
outdir ?= $(root)
spec ?= $(root)/packaging/rpm/chiltuipa.spec

srpm:
	dnf -y install git-core rpm-build tar gzip
	cd $(root) && sh .copr/srpm.sh "$(outdir)" "$(spec)"

.PHONY: srpm
