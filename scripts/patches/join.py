#!/usr/bin/env python3
"""Puts what each of our crates adds to Chilpa's shared files into a clone of Chilpa.

    join.py CHILPA           called by scripts/setup.sh, after the patches and the copy of the crates
    join.py --texts CHILPA   writes the catalogs of our crates anew from their sources: a text that is new comes
                             out with an empty translation to fill in, one that is gone is dropped

What a crate adds is in scripts/patches/<crate>/, so that two changes that each add a crate touch no common line:

    arquitectura   its entry in the list of tools/lint/arquitectura, with its comment
    <language>.po  its texts that are in no catalog of Chilpa's; a text two crates use is in both, with the same words
    cargo.toml     a part for the end of Chilpa's Cargo.toml, such as a profile (optional)
    words.txt      words for tools/lint/permitidas-idioma.txt (optional)

Chilpa's Cargo.lock gets the packages our crates need and it lacks, in the versions of our own Cargo.lock.
Nothing is asked of the network and nothing of Chilpa's is upgraded. That the result is complete is for
`cargo metadata --locked` to say (.github/scripts/drop-in-lock.sh --check).
"""
import importlib.machinery
import importlib.util
import pathlib
import re
import sys
import tomllib

HERE = pathlib.Path(__file__).resolve().parent
REPO = HERE.parents[1]


def read(path):
    return path.read_text(encoding="utf-8")


def write(path, text):
    path.write_text(text, encoding="utf-8", newline="\n")


def our_crates():
    """Our crates, each with its folder here; one without the other is a mistake."""
    crates = {p.parent.name for p in (REPO / "crates").glob("*/Cargo.toml")}
    folders = {p.name for p in HERE.iterdir() if p.is_dir() and p.name != "__pycache__"}
    for name in sorted(crates - folders):
        sys.exit(f"join: the crate {name} has no folder scripts/patches/{name}")
    for name in sorted(folders - crates):
        sys.exit(f"join: scripts/patches/{name} belongs to no crate of ours")
    return sorted(crates)


# The list of the layers, the words, Cargo.toml: lines that are added in one place.

def join_lines(chilpa, crates):
    entries = []
    for name in crates:
        path = HERE / name / "arquitectura"
        text = read(path) if path.is_file() else ""
        if re.findall(r'^    "([^"]+)":', text, re.MULTILINE) != [name]:
            sys.exit(f"join: {path.relative_to(REPO)} must hold the entry of {name} and no other")
        entries.append(text)
    lint = chilpa / "tools/lint/arquitectura"
    start = "\nALLOWED = {\n"
    before, found, after = read(lint).partition(start)
    if not found:
        sys.exit("join: Chilpa's tools/lint/arquitectura has no list ALLOWED")
    write(lint, before + start + "".join(entries) + after)
    for name, target in (("cargo.toml", "Cargo.toml"), ("words.txt", "tools/lint/permitidas-idioma.txt")):
        parts = [read(p) for crate in crates if (p := HERE / crate / name).is_file()]
        write(chilpa / target, read(chilpa / target) + "".join(parts))


# The catalogs, in the form Chilpa's tools/i18n/extract writes: sorted by msgid, each string on one line.

def chilpas_extract(chilpa):
    """Chilpa's own tool as a module, for its rules of what a text is and how it is written."""
    loader = importlib.machinery.SourceFileLoader("extract", str(chilpa / "tools/i18n/extract"))
    spec = importlib.util.spec_from_loader("extract", loader)
    module = importlib.util.module_from_spec(spec)
    sys.dont_write_bytecode = True
    loader.exec_module(module)
    return module


def catalogs(chilpa):
    return {p.parents[1].name: p for p in sorted((chilpa / "crates/chilpa-i18n/translations").glob("*/LC_MESSAGES/chilpa.po"))}


def crate_catalogs(extract, crates, language):
    """{crate: {msgid: (plural, translations)}}, for the crates that have texts of their own."""
    paths = {name: HERE / name / f"{language}.po" for name in crates}
    return {name: extract.read_po(path)[1] for name, path in paths.items() if path.is_file()}


def join_texts(chilpa, crates):
    extract = chilpas_extract(chilpa)
    known = catalogs(chilpa)
    for path in sorted(HERE.glob("*/*.po")):
        if path.stem not in known:
            sys.exit(f"join: {path.relative_to(REPO)}: Chilpa has no catalog {path.stem}")
    for language, path in known.items():
        header, chilpas = extract.read_po(path)
        ours, owner = {}, {}
        for name, texts in crate_catalogs(extract, crates, language).items():
            for msgid, entry in texts.items():
                # A text Chilpa has without a plural and a crate of ours counts with is the one that is in both.
                if msgid in chilpas and (entry[0] is None or chilpas[msgid][0] is not None):
                    sys.exit(f"join: {language}: Chilpa has the text {msgid!r} itself: take it out of {name}")
                if ours.setdefault(msgid, entry) != entry:
                    sys.exit(f"join: {language}: {owner[msgid]} and {name} have other words for the text {msgid!r}")
                owner.setdefault(msgid, name)
        texts = chilpas | ours
        extract.write_po(path, header, {msgid: texts[msgid][0] for msgid in sorted(texts)}, texts)


def write_texts(chilpa, crates):
    """The catalogs of our crates, from their sources and the translations that are there."""
    # After scripts/setup.sh our texts are among Chilpa's, and all of them would be dropped here.
    if any((chilpa / "crates" / name).exists() for name in crates):
        sys.exit("join: --texts needs a clone of Chilpa without our crates: scripts/setup.sh was run in this one")
    extract = chilpas_extract(chilpa)
    wanted, plurals = {}, {}
    for name in crates:
        texts = wanted[name] = set()
        for path in sorted((REPO / "crates" / name).rglob("*.rs")):
            if "/target/" in path.as_posix():
                continue
            source = path.read_text(encoding="utf-8")
            for call in extract.TWO:
                found = {extract.unescape(m[1]): extract.unescape(m[2]) for m in call.finditer(source)}
                plurals.update(found)
                texts.update(found)
            for call in extract.ONE:
                texts.update(extract.unescape(m[1]) for m in call.finditer(source))
    empty = set()
    for language, path in catalogs(chilpa).items():
        header, chilpas = extract.read_po(path)
        have = dict(chilpas)
        for texts in crate_catalogs(extract, crates, language).values():
            have.update(texts)
        for name in crates:
            entries = {msgid: plurals.get(msgid) for msgid in sorted(wanted[name])
                       if msgid not in chilpas or (msgid in plurals and chilpas[msgid][0] is None)}
            target = HERE / name / f"{language}.po"
            if entries:
                extract.write_po(target, header, entries, have)
            else:
                target.unlink(missing_ok=True)
            if language != "en":
                empty.update(msgid for msgid in entries if msgid not in have or not all(have[msgid][1]))
    for msgid in sorted(empty):
        print(f"to translate: {msgid!r}")


# Cargo.lock.

def version_key(version):
    """The order of semver, as far as a lock file needs it."""
    core, _, build = version.partition("+")
    core, _, pre = core.partition("-")
    parts = [(0, int(p), "") if p.isdigit() else (1, 0, p) for p in pre.split(".")] if pre else []
    return [int(p) for p in core.split(".")], not pre, parts, build


def compatible(one, other):
    """Cargo keeps only one of two such versions."""
    if "-" in one + other:
        return one == other
    a, b = version_key(one)[0], version_key(other)[0]
    first = next((i for i, n in enumerate(a) if n), 2)
    return a[:first + 1] == b[:first + 1]


def parse_lock(text, chilpas_source=None):
    """{(name, version, source): (checksum, {its dependencies, as such keys})}."""
    packages = tomllib.loads(text)["package"]
    def key(p):
        source = p.get("source")
        # Chilpa's crates are a git dependency here and members of the workspace there.
        return p["name"], p["version"], None if source and source.split("?")[0] == chilpas_source else source
    by_name = {}
    for p in packages:
        by_name.setdefault(p["name"], []).append((p, key(p)))
    def find(dependency):
        name, version, source = re.fullmatch(r"(\S+)(?: (\S+))?(?: \((.+)\))?", dependency).groups()
        found = [k for p, k in by_name[name] if version in (None, p["version"]) and source in (None, p.get("source"))]
        assert len(found) == 1, dependency
        return found[0]
    return {key(p): (p.get("checksum"), {find(d) for d in p.get("dependencies", [])}) for p in packages}


def render_lock(head, packages):
    names, versions = {}, {}
    for name, version, _ in packages:
        names[name] = names.get(name, 0) + 1
        versions[name, version] = versions.get((name, version), 0) + 1
    order = lambda key: (key[0], version_key(key[1]), key[2] or "")
    def said(key):
        name, version, source = key
        if names[name] == 1:
            return name
        return f"{name} {version}" + (f" ({source})" if versions[name, version] > 1 and source else "")
    out = [head]
    for key in sorted(packages, key=order):
        checksum, dependencies = packages[key]
        out.append(f'\n[[package]]\nname = "{key[0]}"\nversion = "{key[1]}"\n')
        if key[2]:
            out.append(f'source = "{key[2]}"\n')
        if checksum:
            out.append(f'checksum = "{checksum}"\n')
        if dependencies:
            out.append("dependencies = [\n" + "".join(f' "{said(d)}",\n' for d in sorted(dependencies, key=order)) + "]\n")
    return "".join(out)


def merge_lock(theirs_text, ours_text, crates, chilpas_source):
    """Chilpa's lock with our crates and what they need. A package Chilpa locks stays at Chilpa's version."""
    head = theirs_text.partition("\n[[package]]\n")[0]
    packages = parse_lock(theirs_text)
    if render_lock(head, packages) != theirs_text:
        sys.exit("join: Chilpa's Cargo.lock is written in a form this script does not know")
    ours = parse_lock(ours_text, chilpas_source)
    by_name = {}
    for key in packages:
        by_name.setdefault(key[0], []).append(key)
    def place(key):
        """The key in the result for one of our lock."""
        near = [k for k in by_name.get(key[0], []) if compatible(k[1], key[1])]
        return key if key in packages else (near or [key])[0]
    roots = {k for k in ours if k[0] in crates and k[2] is None}
    if {k[0] for k in roots} != set(crates):
        sys.exit(f"join: not in our Cargo.lock: {', '.join(sorted(set(crates) - {k[0] for k in roots}))}")
    todo, seen = list(roots), set(roots)
    while todo:
        key = todo.pop()
        # Chilpa has another version of it: what that one needs is in Chilpa's lock already.
        if place(key) != key:
            continue
        checksum, dependencies = ours[key]
        checksum, kept = packages.get(key, (checksum, set()))
        # Also for a package Chilpa locks: ours may switch on a feature of it that needs one more. What it has
        # already stays at Chilpa's version, also where its range allows the other one that we lock.
        has = {d[0] for d in kept}
        used = {d for d in dependencies if d[0] not in has or place(d) in kept}
        packages[key] = checksum, kept | {place(d) for d in used}
        todo += used - seen
        seen |= used
    return render_lock(head, packages)


def join_lock(chilpa, crates):
    path = chilpa / "Cargo.lock"
    url = tomllib.loads(read(REPO / "Cargo.toml"))["workspace"]["dependencies"]["chilpa-api"]["git"]
    write(path, merge_lock(read(path), read(REPO / "Cargo.lock"), crates, f"git+{url}"))


def main(arguments):
    texts = arguments[:1] == ["--texts"]
    if len(arguments) != 1 + texts or not (chilpa := pathlib.Path(arguments[-1])).joinpath("Cargo.lock").is_file():
        sys.exit("usage: join.py [--texts] CHILPA, a clone of Chilpa at the pin")
    crates = our_crates()
    if texts:
        write_texts(chilpa, crates)
        return
    join_lines(chilpa, crates)
    join_texts(chilpa, crates)
    join_lock(chilpa, crates)


if __name__ == "__main__":
    main(sys.argv[1:])
