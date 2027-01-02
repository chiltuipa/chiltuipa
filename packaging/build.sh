#!/bin/bash
# Builds the rpm, the deb and the Flatpak bundle from a clean clone of this
# repository. Needs git, python3 (3.11 or newer) and podman, and a network. Nothing else is
# installed on the host: the tools are in containers.
#
#   packaging/build.sh
#
# Steps: models, rpm, appimage (needs the old and licenses steps first), old (the program on glibc 2.34), deb (also makes the archive; runs old first), flatpak, licenses (default: all). Results: build/out/*.rpm, *.deb, *.flatpak and SHA256SUMS.
# DJ_MODELS_ASSET=/path/to/asset.tar.gz-or-dir stages verified DJ models; DJ_MODELS_PROFILE=default|small|all (default: default).
# CHILTUIPA_RELEASE=1 requires every model in the profile to be present and verified (otherwise missing models print NOTICE).
# WORK=/some/folder moves the build folder; JOBS=n sets the compiler jobs;
# CPUS=n and MEMORY=size (default 8 and 8g) limit each container.
# The version is 0.1.N, made by version.sh from the commit count; RELEASE sets the package release;
# "chiltuipa --version" shows the version and the commit.
set -euo pipefail
repo=$(cd "$(dirname "$0")/.." && pwd)
work=${WORK:-$repo/build}
jobs=${JOBS:-8}
cpus=${CPUS:-8}
memory=${MEMORY:-8g}
chilpa_url=${CHILPA_URL:-https://github.com/vicrodh/chilpa.git}
mkdir -p "$work"/{cargo,out,target-rpm,target-deb,target-old,target-arch,flatpak}
cd "$repo"
packaging=$repo/packaging
. "$packaging/version.sh"

# Chilpa at the commit the crate was written for, with the crate in it.
if [ -d "$work/chilpa/.git" ]; then
    git -C "$work/chilpa" reset --hard --quiet
    git -C "$work/chilpa" clean -fdq
else
    git clone --quiet "$chilpa_url" "$work/chilpa"
fi
"$repo/scripts/setup.sh" "$work/chilpa"

# An image is built when it is missing or its Containerfile has changed (a cached or loaded one is kept).
image() { # name Containerfile
    sum=$(sha256sum "$packaging/containers/$2" | cut -d' ' -f1)
    [ "$(podman image inspect -f '{{index .Config.Labels "containerfile"}}' "$1" 2>/dev/null)" = "$sum" ] ||
        podman build -q -t "$1" --label "containerfile=$sum" -f "$packaging/containers/$2" "$packaging/containers"
}

run() { # image script target-folder [extra podman arguments]
    image=$1; script=$2; target=$3; shift 3
    podman run --rm --memory="$memory" --cpus="$cpus" --security-opt label=disable "$@" \
        -v "$work/chilpa:/src" -v "$work/cargo:/cargo" -v "$target:/target" -v "$work/out:/out" \
        -v "$repo:/repo:ro" -v "$packaging:/packaging:ro" \
        -e CARGO_HOME=/cargo -e CARGO_TARGET_DIR=/target -e JOBS="$jobs" -e HOME=/tmp \
        -e PKG_VERSION -e PKG_COMMIT -e RELEASE -e CHILTUIPA_RELEASE="${CHILTUIPA_RELEASE:-0}" -e CHILTUIPA_VERSION="$PKG_VERSION" -e CHILTUIPA_COMMIT="$PKG_COMMIT" \
        "$image" sh "/packaging/inside/$script"
}

steps=${*:-all}
wants() { case " $steps " in *" all "*|*" $1 "*) return 0;; esac; return 1; }

# One failing step must not stop the others silently: every step runs in its own subshell, a failure is
# written down, steps that need its result are skipped and named, SHA256SUMS is written for the files that
# exist, and the script ends with a non-zero status and a list of what failed.
failed=()
step() { # name command...
    name=$1; shift
    # A separate bash process: "set -e" does not work inside the condition of an if (not even in a subshell), so a
    # failing first command of a step would be swallowed. A new process has its own, working, "set -e".
    if bash -c 'set -euo pipefail; "$@"' bash "$@"; then echo "STEP OK: $name"; else echo "STEP FAILED: $name" >&2; failed+=("$name"); fi
}
has_failed() { case " ${failed[*]:-} " in *" $1 "*) return 0;; esac; return 1; }
need() { # name needed-step: refuses to run when the needed step failed
    if has_failed "$2"; then echo "STEP SKIPPED: $1 (needs $2, which failed)" >&2; failed+=("$1(skipped:$2)"); return 1; fi
}

do_models() {
    # Always start empty so an earlier run or profile never leaks unchecked files into this build.
    rm -rf "$work/out/dj-models"
    mode_flag=--allow-missing
    [ "${CHILTUIPA_RELEASE:-0}" = 1 ] && mode_flag=--release
    asset_src="${DJ_MODELS_ASSET:-$work/dj-models-asset}"
    profile="${DJ_MODELS_PROFILE:-default}"
    bash "$packaging/models/fetch-models.sh" --manifest "$packaging/models.toml" --profile "$profile" \
        --from-asset "$asset_src" --out "$work/out/dj-models/models" --copy-licences "$work/out/dj-models/licenses" "$mode_flag"
}
do_rpm() {
    image chiltuipa-builder builder.Containerfile
    run chiltuipa-builder licenses.sh "$work/target-rpm"
    run chiltuipa-builder library.sh "$work/target-rpm"
    run chiltuipa-builder rpm.sh "$work/target-rpm"
}
do_licenses() { image chiltuipa-builder builder.Containerfile; run chiltuipa-builder licenses.sh "$work/target-rpm"; }
# The program for the deb, the archive and the AppImage: built once on the oldest glibc (AlmaLinux 9, 2.34).
do_old() { image chiltuipa-old old.Containerfile; run chiltuipa-old old.sh "$work/target-old"; [ -d "$work/out/library" ] || run chiltuipa-old library.sh "$work/target-old"; }
# What the packages for old systems carry (private SQLite and PipeWire), and the manual page and completions.
do_private() { image chiltuipa-old old.Containerfile; run chiltuipa-old private.sh "$work/target-old"; }
# The rpms made from the old program: one for RHEL 10, openSUSE and others, one for RHEL, Alma and Rocky 9 (built in the Fedora builder, which has rpmbuild).
do_rpmold() { image chiltuipa-builder builder.Containerfile; run chiltuipa-builder rpm-old.sh "$work/target-rpm"; }
# The pacman package: aur/test.sh makes it from the same PKGBUILD as the AUR and the archive of this build.
do_arch() { WORK="$work" "$packaging/aur/test.sh"; }
do_deb() { image chiltuipa-deb deb.Containerfile; run chiltuipa-deb deb.sh "$work/target-deb"; }
# The AppImage, from the program of the old step (needs the network for the two pinned tools, see appimage/tools.lock).
do_appimage() { image chiltuipa-old old.Containerfile; run chiltuipa-old appimage.sh "$work/target-old"; }
do_flatpak() {
    image chiltuipa-flatpak flatpak.Containerfile
    # The Flatpak build gets the licence texts and the metadata inside the source folder.
    rm -rf "$work/chilpa/_pkg"; mkdir "$work/chilpa/_pkg"
    printf "%s" "$PKG_COMMIT" > "$work/chilpa/_pkg/commit"; printf "%s" "$PKG_VERSION" > "$work/chilpa/_pkg/version"
    cp -r "$packaging/desktop" "$work/chilpa/_pkg/desktop"
    cp "$work"/out/licenses/{LICENSE,LICENSE.chilpa,THIRD-PARTY-LICENSES.txt} "$repo/README.md" \
       "$packaging/flatpak/io.github.chiltuipa.Chiltuipa.metainfo.xml" "$work/chilpa/_pkg/"
    if [ -d "$work/out/dj-models/models" ] && [ -n "$(ls -A "$work/out/dj-models/models" 2>/dev/null)" ]; then
        cp -r "$work/out/dj-models/models" "$work/chilpa/_pkg/models"
        [ -d "$work/out/dj-models/licenses" ] && cp -r "$work/out/dj-models/licenses" "$work/chilpa/_pkg/models-licenses"
    elif [ "${CHILTUIPA_RELEASE:-0}" = 1 ]; then
        echo "build.sh: CHILTUIPA_RELEASE=1 requires staged DJ models for Flatpak" >&2
        return 1
    else
        echo "NOTICE: Flatpak built without DJ models (no DJ models staged in $work/out/dj-models/models)." >&2
    fi
    # The release in the metainfo is the version of this build (the file in the repository keeps 0.1.0 as a placeholder).
    sed -i "s|<release version=\"[^\"]*\"|<release version=\"$PKG_VERSION\"|" "$work/chilpa/_pkg/io.github.chiltuipa.Chiltuipa.metainfo.xml"
    # flatpak-builder needs to make user namespaces inside the container.
    podman run --rm --memory="$memory" --cpus="$cpus" --security-opt label=disable --security-opt seccomp=unconfined --security-opt unmask=ALL \
        --cap-add=SYS_ADMIN --cap-add=NET_ADMIN --device /dev/fuse \
        -v "$work/flatpak:/work" -v "$work/out:/out" -v "$repo:/repo:ro" -v "$packaging:/packaging:ro" \
        -v "$work/chilpa:/work/chilpa-src:ro" -e JOBS="$jobs" -e PKG_VERSION -e PKG_COMMIT -e RELEASE \
        chiltuipa-flatpak sh /packaging/inside/flatpak.sh
}

# the steps run in processes of their own (see step), which need these
export -f image run do_models do_licenses do_rpm do_old do_private do_rpmold do_deb do_appimage do_arch do_flatpak
export work repo packaging jobs cpus memory chilpa_url
if wants models || wants rpm || wants deb || wants rpmold || wants appimage || wants flatpak; then step models do_models; fi
wants rpm && step rpm do_rpm
# "licenses" alone makes the licence list; the old step needs it, so it runs first when the old step is wanted
if [ "$steps" != all ] && wants licenses; then step licenses do_licenses; fi
if wants old || wants private || wants deb || wants rpmold || wants appimage || wants arch; then step old do_old; fi
if wants private || wants deb || wants rpmold || wants arch; then need private old && step private do_private; fi
wants deb && { need deb old && need deb private && step deb do_deb; }
wants rpmold && { need rpmold old && need rpmold private && step rpmold do_rpmold; }
wants arch && { need arch deb && step arch do_arch; }
wants appimage && { need appimage old && step appimage do_appimage; }
wants flatpak && step flatpak do_flatpak

cd "$work/out"
rm -f SHA256SUMS
# Everything that exists gets a checksum, also when a step failed. It holds the rpm, deb, archive, AppImage (and its
# .zsync), Flatpak and the other packages of this build: exactly the files that are uploaded to the release.
files=$(ls *.rpm *.deb *.tar.gz *.flatpak *.AppImage *.AppImage.zsync *.pkg.tar.zst 2>/dev/null || true)
[ -n "$files" ] && sha256sum $files > SHA256SUMS && cat SHA256SUMS
if [ ${#failed[@]} -gt 0 ]; then
    echo "BUILD FAILED, these steps did not finish: ${failed[*]}" >&2
    exit 1
fi
