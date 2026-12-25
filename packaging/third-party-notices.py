#!/usr/bin/env python3
"""Writes THIRD-PARTY-NOTICES.md (in the repository root): everything by other authors that
is built into the Skrinchik program file for Linux, Windows and macOS, with its licence and the
licence texts and their copyright lines. The texts are taken from the sources themselves:
the Rust libraries' packages in the cargo registry (the Opus library comes inside one of
them), the Tesseract and Leptonica sources that the build downloads, and the font licences
in assets/fonts.

    python3 packaging/third-party-notices.py

Run it again after the dependencies change (Cargo.lock) and commit the result. Needs the
dependencies downloaded (`cargo fetch`) and the program built once, so that the Tesseract
and Leptonica sources are in the per-user build folder (see "Build and run" in README.md)."""
import hashlib
import json
import os
import re
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "THIRD-PARTY-NOTICES.md")
TARGETS = ["x86_64-unknown-linux-gnu", "x86_64-pc-windows-msvc", "aarch64-apple-darwin", "x86_64-apple-darwin"]
LICENCE_FILE = re.compile(r"^(licen[sc]e|copying|notice|unlicense|copyright)", re.I)


def metadata(target):
    out = subprocess.run(["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", target], cwd=ROOT, capture_output=True, text=True, check=True)
    return json.loads(out.stdout)


def used_packages():
    """The packages whose code is linked into the program: everything reachable from it
    through normal dependencies. What only build scripts and tests use is left out."""
    found = {}
    for target in TARGETS:
        meta = metadata(target)
        by_id = {p["id"]: p for p in meta["packages"]}
        nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
        root = meta["resolve"]["root"]
        todo, seen = [root], {root}
        while todo:
            node = nodes[todo.pop()]
            for dep in node["deps"]:
                if all(k["kind"] in ("dev", "build") for k in dep["dep_kinds"]):
                    continue
                if dep["pkg"] not in seen:
                    seen.add(dep["pkg"])
                    todo.append(dep["pkg"])
        for pid in seen - {root}:
            p = by_id[pid]
            found[(p["name"], p["version"])] = p
    return [found[k] for k in sorted(found, key=lambda k: (k[0].lower(), k[1]))]


def is_apache(text):
    return "Apache License" in text[:400] and "TERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION" in text


def read(path):
    return open(path, encoding="utf-8", errors="replace").read().strip()


def licence_files(pkg):
    """(file name, text) of the licence files of a package; the bundled fonts' ones too."""
    folder = os.path.dirname(pkg["manifest_path"])
    places = [folder]
    if os.path.isdir(os.path.join(folder, "fonts")):
        places.append(os.path.join(folder, "fonts"))
    files = []
    for place in places:
        for name in sorted(os.listdir(place)):
            path = os.path.join(place, name)
            fonts = place != folder
            if os.path.isfile(path) and (LICENCE_FILE.match(name) or (fonts and name.lower().endswith(".txt"))):
                try:
                    text = read(path)
                except OSError:
                    continue
                if text:
                    files.append((("fonts/" if fonts else "") + name, text))
    return files


def chosen(pkg, files):
    """Of a package's licence files, the ones that apply: where the licence is a choice that
    includes MIT, the MIT text (its copyright line is what has to be kept); the long Apache
    text is not repeated for every package — it is printed once at the end."""
    expr = pkg.get("license") or ""
    options = re.split(r"\s+OR\s+|/", expr)
    mit = [f for f in files if "mit" in f[0].lower() or f[1].lstrip().lower().startswith(("mit license", "the mit license", "permission is hereby granted"))]
    if any(o.strip(" ()") == "MIT" for o in options) and mit and " AND " not in expr:
        return mit[:1], False
    kept = [f for f in files if not is_apache(f[1])]
    return kept, len(kept) != len(files)


def engine_sources(packages):
    """Tesseract and Leptonica as the `tesseract-rs` package builds them: (name, version,
    licence, home page, licence text). The versions are the ones its build script names; the
    texts are in the sources it downloaded into the per-user build folder."""
    crate = next(p for p in packages if p["name"] == "tesseract-rs")
    script = read(os.path.join(os.path.dirname(crate["manifest_path"]), "build.rs"))
    cache = os.environ.get("TESSERACT_RS_CACHE_DIR")
    if not cache:
        if sys.platform == "win32":
            cache = os.path.join(os.environ["APPDATA"], "tesseract-rs")
        elif sys.platform == "darwin":
            cache = os.path.expanduser("~/Library/Application Support/tesseract-rs")
        else:
            cache = os.path.expanduser("~/.tesseract-rs")
    sources = os.path.join(cache, "build", crate["version"], "third_party")
    found = []
    for name, const, licence, home, file in [
        ("Tesseract OCR", "TESSERACT_VERSION", "Apache-2.0", "https://github.com/tesseract-ocr/tesseract", "tesseract/LICENSE"),
        ("Leptonica", "LEPTONICA_VERSION", "BSD-2-Clause", "https://github.com/DanBloomberg/leptonica", "leptonica/leptonica-license.txt"),
    ]:
        version = re.search(const + r': &str = "([^"]+)"', script)
        path = os.path.join(sources, file)
        if not version or not os.path.isfile(path):
            sys.exit(f"{name}: no version in the build script of tesseract-rs or no {path}. Build the program once (`cargo build`) and run this again.")
        found.append((name, version.group(1), licence, home, read(path)))
    return found


def sound_codec(packages):
    """The Opus library as the `opusic-sys` package carries and builds it: (name, version,
    licence, home page). Its licence text is the package's own licence file, which is among
    the texts of the Rust libraries."""
    crate = next(p for p in packages if p["name"] == "opusic-sys")
    folder = os.path.join(os.path.dirname(crate["manifest_path"]), "opus")
    version = re.search(r'PACKAGE_VERSION="([^"]+)"', read(os.path.join(folder, "package_version")))
    if not version or not os.path.isfile(os.path.join(folder, "COPYING")):
        sys.exit(f"Opus: no version or no licence in {folder}.")
    return ("Opus (libopus)", version.group(1), "BSD-3-Clause", "https://opus-codec.org")


def main():
    packages = used_packages()
    engine = engine_sources(packages)
    opus = sound_codec(packages)
    apache_text = None
    blocks = {}  # hash of text -> [text, [who]]
    order = []
    plain = []   # packages with no licence file of their own
    needs_apache = []

    def add(text, who):
        h = hashlib.sha256(re.sub(r"\s+", " ", text).encode()).hexdigest()
        if h not in blocks:
            blocks[h] = [text, []]
            order.append(h)
        blocks[h][1].append(who)

    for name, version, _, _, text in engine:
        if is_apache(text):
            apache_text = apache_text or text
            needs_apache.append(f"{name} {version}")
        else:
            add(text, f"{name} {version}")
    add(read(os.path.join(ROOT, "assets/fonts/LICENSE.txt")), "Inter font (assets/fonts/LICENSE.txt)")
    add(read(os.path.join(ROOT, "assets/fonts/LICENSE-DejaVu.txt")), "DejaVu Sans Mono font (assets/fonts/LICENSE-DejaVu.txt)")
    for p in packages:
        files = licence_files(p)
        if apache_text is None:
            apache_text = next((t for _, t in files if is_apache(t)), None)
        keep, apache = chosen(p, files)
        who = f"{p['name']} {p['version']}"
        if apache or "Apache-2.0" in (p.get("license") or "") and not keep:
            needs_apache.append(who)
        if not keep and not apache:
            plain.append(p)
        for name, text in keep:
            add(text, f"{who} ({name})")

    out = []
    w = out.append
    w("# Third-party notices\n")
    w("Skrinchik itself is free software under the GNU General Public License, version 3 or")
    w("later (see `LICENSE`). Its program file for Linux, Windows and macOS also contains the work of")
    w("other authors listed below: the text recognition engine, the codec for the sound of")
    w("recordings, fonts and Rust libraries. Each")
    w("is used under the licence named beside it. Where a library offers a choice of licences,")
    w("Skrinchik uses it under the MIT licence when that is one of the choices, otherwise under")
    w("the Apache License 2.0.\n")
    w("The language models for text recognition are not part of the program: it downloads the")
    w("ones the user asks for from [tessdata_fast](https://github.com/tesseract-ocr/tessdata_fast)")
    w("(Apache License 2.0).\n")
    w("The H.264 video codec for screen recordings is not part of the program either:")
    w("it is the OpenH264 library, which the program downloads from Cisco when the user asks for")
    w("it and which the user can remove in Preferences. OpenH264 Video Codec provided by Cisco")
    w("Systems, Inc. The terms Cisco provides it on are in")
    w("`assets/licenses/OpenH264-BINARY-LICENSE.txt` and are shown in the program.\n")
    w("This file is generated by `packaging/third-party-notices.py` from the sources themselves;")
    w("run it again when the dependencies change.\n")
    w("## Text recognition engine\n")
    w("Compiled from source and linked into the program through the `tesseract-rs` library.\n")
    w("| Library | Version | Licence | Source |")
    w("|---|---|---|---|")
    for name, version, licence, home, _ in engine:
        w(f"| {name} | {version} | {licence} | {home} |")
    w("")
    w("## Sound codec\n")
    w("The sound of screen recordings is packed with Opus. Its library is compiled from source")
    w("and linked into the program through the `opusic-sys` library, whose licence text below")
    w("is the one of Opus itself.\n")
    w("| Library | Version | Licence | Source |")
    w("|---|---|---|---|")
    w("| {} | {} | {} | {} |".format(*opus))
    w("")
    w("## Fonts\n")
    w("| Font | Licence | Source |")
    w("|---|---|---|")
    w("| Inter (Regular, SemiBold, Bold) | SIL Open Font License 1.1 | https://github.com/rsms/inter |")
    w("| DejaVu Sans Mono | Bitstream Vera and Arev font licences; the DejaVu changes are in the public domain | https://dejavu-fonts.github.io |")
    w("| Phosphor Icons | MIT | https://phosphoricons.com (through the `egui-phosphor` library) |")
    w("")
    w("The program file also carries the fonts that come with the `epaint_default_fonts` library:")
    w("Ubuntu Light (Ubuntu Font Licence 1.0), Hack (MIT, with Bitstream Vera terms), Noto Emoji")
    w("(SIL Open Font License 1.1) and emoji-icon-font (MIT). The licence texts of all these")
    w("fonts are among the texts below.\n")
    w(f"## Rust libraries ({len(packages)})\n")
    w("| Library | Version | Licence | Source |")
    w("|---|---|---|---|")
    for p in packages:
        src = p.get("repository") or p.get("homepage") or f"https://crates.io/crates/{p['name']}"
        w(f"| {p['name']} | {p['version']} | {p.get('license') or 'see the package'} | {src} |")
    w("")
    w("## Licence texts\n")
    w("Identical texts are printed once, with everything they come from.\n")
    for h in order:
        text, who = blocks[h]
        w("### " + "; ".join(who) + "\n")
        w("```text")
        w(text.replace("```", "'''"))
        w("```\n")
    if plain:
        w("## Libraries whose package carries no licence file\n")
        w("Their licence is the one named in the table above; the text is in the library's source")
        w("repository.\n")
        for p in plain:
            w(f"- {p['name']} {p['version']} — {p.get('license')}")
        w("")
    if apache_text:
        w("## Apache License 2.0\n")
        w("Applies to what is used under it: " + ", ".join(needs_apache) + ".\n")
        w("```text")
        w(apache_text)
        w("```")
    with open(OUT, "w", encoding="utf-8") as f:
        f.write("\n".join(out) + "\n")
    print(f"{OUT}: {len(packages)} libraries, {len(order)} licence texts, {len(plain)} without a licence file, {os.path.getsize(OUT) // 1024} KB")


if __name__ == "__main__":
    sys.exit(main())
