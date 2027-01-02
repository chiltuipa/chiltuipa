%global debug_package %{nil}
# The dependencies are the ones rpm finds in the program itself.
#
# Two ways to build this package:
#   COPR and plain rpmbuild: from the source archive of this repository, with the
#   network on (cargo fetches Chilpa at the commit Cargo.lock pins). .copr/Makefile
#   makes the source rpm and sets pkg_version, pkg_release and commit below.
#   packaging/build.sh: "rpmbuild --with prebuilt", the program built beforehand.
%bcond_with prebuilt
# dj_models: build the separate chiltuipa-dj-models noarch subpackage when model files are staged.
%bcond_with dj_models
# legacy: the package for systems whose own SQLite is too old (RHEL, AlmaLinux, Rocky 9). The program stays in
# /usr/lib/chiltuipa with a SQLite of its own next to it, started by a small script at /usr/bin/chiltuipa; nothing of the
# system is replaced. Only with --with prebuilt (the program built on AlmaLinux 9 by packaging/inside/old.sh).
%bcond_with legacy
# The COPR repository file (what "dnf copr enable aclater/chiltuipa" writes), so that a downloaded rpm gets its updates.
# Only where the COPR project builds for the system: Fedora today. A system without that target must not get a source
# that does not exist (it would break every "dnf update"): the rpms of packaging/inside/rpm-old.sh define no_copr_repo.
%if 0%{?fedora} && !0%{?no_copr_repo}
%global with_coprrepo 1
%endif
%{!?pkg_version:%global pkg_version 0.1.0}
%{!?pkg_release:%global pkg_release 2}
%{!?commit:%global commit unknown}
%global crate_licenses_default Apache-2.0 AND Apache-2.0 WITH LLVM-exception AND BSD-2-Clause AND BSD-3-Clause AND CC0-1.0 AND CDLA-Permissive-2.0 AND ISC AND MIT AND MPL-2.0 AND Unicode-3.0 AND Unlicense AND Zlib
Name:           chiltuipa
Version:        %{pkg_version}
Release:        %{pkg_release}%{?dist}
Summary:        Music player for your terminal
License:        %{?crate_licenses}%{!?crate_licenses:%{crate_licenses_default}}
URL:            https://github.com/chiltuipa/chiltuipa
%if %{without legacy}
# SQLite 3.38 or newer (the program calls unixepoch()), by each system's own name: Fedora, RHEL and others sqlite-libs, openSUSE libsqlite3-0.
Requires:       (sqlite-libs >= 3.38 or libsqlite3-0 >= 3.38)
%else
# The private SQLite is not offered to, or asked of, the system.
%global __provides_exclude_from ^%{_prefix}/lib/chiltuipa/
%global __requires_exclude ^libsqlite3\\.so
%endif
Recommends:     bubblewrap
Recommends:     chiltuipa-dj-models
Obsoletes:      chilpa-tui < 0.1.1
Provides:       chilpa-tui = %{version}-%{release}
%if %{with prebuilt}
Source0:        chiltuipa
Source1:        LICENSE
Source2:        LICENSE.chilpa
Source3:        THIRD-PARTY-LICENSES.txt
Source4:        README.md
Source5:        io.github.chiltuipa.Chiltuipa.desktop
Source6:        io.github.chiltuipa.Chiltuipa.svg
Source7:        icon-16.png
Source8:        icon-32.png
Source9:        icon-48.png
Source10:       icon-64.png
Source11:       icon-128.png
Source12:       icon-256.png
Source13:       chiltuipa.1
Source14:       chiltuipa.bash
Source15:       chiltuipa.zsh
Source16:       chiltuipa.fish
%if %{with legacy}
Source17:       chiltuipa-legacy.sh
Source18:       libsqlite3.so.0
%endif
%else
Source0:        %{name}-%{commit}.tar.gz
# Each system by its own names (Fedora, RHEL and its clones; openSUSE).
%if 0%{?suse_version}
BuildRequires:  rust cargo gcc gcc-c++ clang clang-devel cmake nasm pkgconf-pkg-config
BuildRequires:  alsa-devel libjack-devel libpulse-devel pipewire-devel
BuildRequires:  dbus-1-devel libopenssl-devel sqlite3-devel make perl git-core jq binutils curl
BuildRequires:  desktop-file-utils hicolor-icon-theme
Requires:       hicolor-icon-theme
%else
BuildRequires:  rust cargo gcc gcc-c++ clang clang-devel cmake nasm pkgconf-pkg-config
BuildRequires:  alsa-lib-devel pipewire-jack-audio-connection-kit-devel pulseaudio-libs-devel pipewire-devel
BuildRequires:  dbus-devel openssl-devel sqlite-devel make perl-core git-core jq binutils curl
BuildRequires:  desktop-file-utils
%endif
%endif

%description
A music player for your terminal: library, search, queue and playback.
It has its own program name, chiltuipa.

%if %{with dj_models}
%package dj-models
Summary:        Pre-trained models for chiltuipa DJ mode
BuildArch:      noarch
License:        MIT

%description dj-models
Beat, voice and stem-separation models for chiltuipa DJ mode so :dj works right
after installation without downloading anything. Installed by default through
Recommends and may be removed or left out to save disk space.
%endif

%prep
%if %{without prebuilt}
%autosetup -n %{name}-%{commit}
%endif

%build
%if %{without prebuilt}
export CARGO_HOME=%{_builddir}/cargo
export CARGO_TARGET_DIR=%{_builddir}/target
export CHILTUIPA_COMMIT=%{commit}
export CHILTUIPA_VERSION=%{version}
export RUSTFLAGS="--remap-path-prefix=%{_builddir}=."
# Fedora does not package cargo-about; the licence list of the crates linked is made here.
cargo install cargo-about --version 0.9.3 --locked --features cli --root %{_builddir}/tools
cargo build --release --locked -p chiltuipa -j %{_smp_build_ncpus}
%{_builddir}/tools/bin/cargo-about generate --locked --manifest-path crates/chiltuipa/Cargo.toml \
  -c packaging/licenses/about.toml packaging/licenses/about.hbs -o THIRD-PARTY-LICENSES.txt
grep -q "Mozilla Public License Version 2.0" THIRD-PARTY-LICENSES.txt
chilpa_rev=$(sed -n 's/^chilpa-api = .*rev = "\([0-9a-f]*\)".*/\1/p' Cargo.toml | head -n 1)
test -n "$chilpa_rev"
{
  printf '\nPatched copies shipped from Chilpa\n'
  printf '==================================\n'
  printf 'These MPL-2.0 crates are built from patched copies under vendor/ in Chilpa:\n'
  printf '  - symphonia-format-isomp4 (MPL-2.0): https://github.com/vicrodh/chilpa/tree/%s/vendor/symphonia-format-isomp4\n' "$chilpa_rev"
  printf '  - symphonia-format-ogg (MPL-2.0): https://github.com/vicrodh/chilpa/tree/%s/vendor/symphonia-format-ogg\n' "$chilpa_rev"
} >> THIRD-PARTY-LICENSES.txt
%{_builddir}/tools/bin/cargo-about generate --locked --manifest-path crates/chiltuipa/Cargo.toml \
  -c packaging/licenses/about.toml --format json > licenses.json 2>/dev/null
jq -r '[.licenses[].id] + ["MIT"] | unique | join(" AND ")' licenses.json > expression.txt
rm -f licenses.json
test -s expression.txt
if [ "$(cat expression.txt)" != "%{crate_licenses_default}" ]; then
  echo "WARNING: the licences of the crates changed to: $(cat expression.txt); update crate_licenses_default in the spec" >&2
fi
# The licence of Chilpa, from the checkout cargo made at the pinned commit.
cp "$(find "$CARGO_HOME/git/checkouts" -maxdepth 3 -name LICENSE -path '*/chilpa-*' | sort | head -n 1)" LICENSE.chilpa
%if %{with dj_models}
mkdir -p %{_builddir}/dj-models/models %{_builddir}/dj-models/licenses
if [ -d %{_sourcedir}/dj-models/models ]; then
  cp -a %{_sourcedir}/dj-models/models/. %{_builddir}/dj-models/models/
  [ -d %{_sourcedir}/dj-models/licenses ] && cp -a %{_sourcedir}/dj-models/licenses/. %{_builddir}/dj-models/licenses/
elif [ -f %{_sourcedir}/chiltuipa-dj-models-v1.tar.gz ]; then
  bash packaging/models/fetch-models.sh --manifest packaging/models.toml --profile default \
    --from-asset %{_sourcedir}/chiltuipa-dj-models-v1.tar.gz \
    --out %{_builddir}/dj-models/models --copy-licences %{_builddir}/dj-models/licenses --release
else
  bash packaging/models/fetch-models.sh --manifest packaging/models.toml --profile default \
    --from-upstream --out %{_builddir}/dj-models/models --copy-licences %{_builddir}/dj-models/licenses --allow-missing
fi
%endif
%endif

%check
%if %{without prebuilt}
# The program starts, and knows its version and the commit it was built from.
%{_builddir}/target/release/chiltuipa --version | grep -Fx "chiltuipa %{version} (%{commit})"
%endif

%install
%if %{with prebuilt}
%if %{with legacy}
install -Dm755 %{SOURCE0} %{buildroot}%{_prefix}/lib/chiltuipa/chiltuipa
install -Dm755 %{SOURCE17} %{buildroot}%{_bindir}/chiltuipa
install -Dm755 %{SOURCE18} %{buildroot}%{_prefix}/lib/chiltuipa/sqlite/libsqlite3.so.0
%else
install -Dm755 %{SOURCE0} %{buildroot}%{_bindir}/chiltuipa
%endif
install -Dm644 %{SOURCE4} %{buildroot}%{_docdir}/%{name}/README.md
d=%{_sourcedir}
for s in 16 32 48 64 128 256; do install -Dm644 $d/icon-$s.png %{buildroot}%{_datadir}/icons/hicolor/${s}x${s}/apps/io.github.chiltuipa.Chiltuipa.png; done
install -Dm644 $d/io.github.chiltuipa.Chiltuipa.svg %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/io.github.chiltuipa.Chiltuipa.svg
install -Dm644 $d/io.github.chiltuipa.Chiltuipa.desktop %{buildroot}%{_datadir}/applications/io.github.chiltuipa.Chiltuipa.desktop
for f in LICENSE LICENSE.chilpa THIRD-PARTY-LICENSES.txt; do install -Dm644 %{_sourcedir}/$f %{buildroot}%{_licensedir}/%{name}/$f; done
%else
install -Dm755 %{_builddir}/target/release/chiltuipa %{buildroot}%{_bindir}/chiltuipa
install -Dm644 README.md %{buildroot}%{_docdir}/%{name}/README.md
d=packaging/desktop
for s in 16 32 48 64 128 256; do install -Dm644 $d/icons/$s.png %{buildroot}%{_datadir}/icons/hicolor/${s}x${s}/apps/io.github.chiltuipa.Chiltuipa.png; done
install -Dm644 $d/io.github.chiltuipa.Chiltuipa.svg %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/io.github.chiltuipa.Chiltuipa.svg
install -Dm644 $d/io.github.chiltuipa.Chiltuipa.desktop %{buildroot}%{_datadir}/applications/io.github.chiltuipa.Chiltuipa.desktop
for f in LICENSE LICENSE.chilpa THIRD-PARTY-LICENSES.txt; do install -Dm644 $f %{buildroot}%{_licensedir}/%{name}/$f; done
%endif
%if %{with legacy}
strip --strip-unneeded %{buildroot}%{_prefix}/lib/chiltuipa/chiltuipa
%else
strip --strip-unneeded %{buildroot}%{_bindir}/chiltuipa
%endif
%if %{with prebuilt}
# Made beforehand by the program itself (the program of a legacy package is built on another system).
d=%{_sourcedir}
cp $d/chiltuipa.1 $d/chiltuipa.bash $d/chiltuipa.zsh $d/chiltuipa.fish .
%else
# The program prints them itself. Through files and not a pipe, so a program that fails stops the build.
%{buildroot}%{_bindir}/chiltuipa --man > chiltuipa.1
for sh in bash zsh fish; do %{buildroot}%{_bindir}/chiltuipa --completion $sh > chiltuipa.$sh; done
%endif
install -Dm644 chiltuipa.1 %{buildroot}%{_mandir}/man1/chiltuipa.1
install -Dm644 chiltuipa.bash %{buildroot}%{_datadir}/bash-completion/completions/chiltuipa
install -Dm644 chiltuipa.zsh %{buildroot}%{_datadir}/zsh/site-functions/_chiltuipa
install -Dm644 chiltuipa.fish %{buildroot}%{_datadir}/fish/vendor_completions.d/chiltuipa.fish
desktop-file-validate %{buildroot}%{_datadir}/applications/io.github.chiltuipa.Chiltuipa.desktop
%if 0%{?with_coprrepo}
install -d %{buildroot}%{_sysconfdir}/yum.repos.d
cat > '%{buildroot}%{_sysconfdir}/yum.repos.d/_copr:copr.fedorainfracloud.org:aclater:chiltuipa.repo' <<'EOF'
[copr:copr.fedorainfracloud.org:aclater:chiltuipa]
name=Copr repo for chiltuipa owned by aclater
baseurl=https://download.copr.fedorainfracloud.org/results/aclater/chiltuipa/fedora-$releasever-$basearch/
type=rpm-md
skip_if_unavailable=True
gpgcheck=1
gpgkey=https://download.copr.fedorainfracloud.org/results/aclater/chiltuipa/pubkey.gpg
repo_gpgcheck=0
enabled=1
enabled_metadata=1
EOF
%endif

%if %{with dj_models}
install -d %{buildroot}%{_datadir}/chiltuipa/models
install -d %{buildroot}%{_licensedir}/chiltuipa-dj-models
if [ -d %{_sourcedir}/dj-models/models ]; then
  dj_src=%{_sourcedir}/dj-models
else
  dj_src=%{_builddir}/dj-models
fi
: > %{_builddir}/dj-models.files
for f in "$dj_src"/models/*; do
    [ -f "$f" ] || continue
    install -m644 "$f" %{buildroot}%{_datadir}/chiltuipa/models/
    printf '%s\n' "%{_datadir}/chiltuipa/models/$(basename "$f")" >> %{_builddir}/dj-models.files
done
for f in "$dj_src"/licenses/*; do
    [ -f "$f" ] || continue
    install -m644 "$f" %{buildroot}%{_licensedir}/chiltuipa-dj-models/
    printf '%%license %s\n' "%{_licensedir}/chiltuipa-dj-models/$(basename "$f")" >> %{_builddir}/dj-models.files
done
%endif

%files
%{_bindir}/chiltuipa
%if %{with legacy}
%dir %{_prefix}/lib/chiltuipa
%{_prefix}/lib/chiltuipa/chiltuipa
%{_prefix}/lib/chiltuipa/sqlite
%endif
%{_mandir}/man1/chiltuipa.1*
%{_datadir}/bash-completion/completions/chiltuipa
%{_datadir}/zsh/site-functions/_chiltuipa
%{_datadir}/fish/vendor_completions.d/chiltuipa.fish
%{_datadir}/applications/io.github.chiltuipa.Chiltuipa.desktop
%{_datadir}/icons/hicolor/*/apps/io.github.chiltuipa.Chiltuipa.*
%if 0%{?with_coprrepo}
%config(noreplace) %{_sysconfdir}/yum.repos.d/_copr:copr.fedorainfracloud.org:aclater:chiltuipa.repo
%endif
%dir %{_docdir}/%{name}
%doc %{_docdir}/%{name}/README.md
%dir %{_licensedir}/%{name}
%license %{_licensedir}/%{name}/LICENSE
%license %{_licensedir}/%{name}/LICENSE.chilpa
%license %{_licensedir}/%{name}/THIRD-PARTY-LICENSES.txt

%if %{with dj_models}
%files dj-models -f %{_builddir}/dj-models.files
%dir %{_datadir}/chiltuipa
%dir %{_datadir}/chiltuipa/models
%dir %{_licensedir}/chiltuipa-dj-models
%endif

%changelog
* Fri Dec 25 2026 aclater <105859+aclater@users.noreply.github.com> - 0.3.0-1
- Chilpa 0.1.6 (library version 72; an older library is raised once, after a question, with a copy kept). Song Swarm, servers, folders and information pages, playlists of servers, :open, sleep timer and loop, manual page and completions. See CHANGELOG.md.
* Fri Dec 25 2026 aclater <105859+aclater@users.noreply.github.com> - 0.2.0-1
- The first full release: home, playlists, ratings, settings, outputs and plugins pages, themes, mouse, screen reader mode.
* Thu Dec 24 2026 aclater <105859+aclater@users.noreply.github.com> - %{version}-%{release}
- Every build is 0.1.N, N the number of commits (packaging/version.sh); the commit is in "chiltuipa --version".
* Thu Dec 24 2026 aclater <105859+aclater@users.noreply.github.com> - 0.1.0-2
- Arrow keys, quit commands, key line, editions, empty-library hint.
* Thu Dec 24 2026 aclater <105859+aclater@users.noreply.github.com> - 0.1.0-1
- First package.
