#!/usr/bin/env python3
"""Write THIRD-PARTY-NOTICES.txt: the licences of the code the packages ship.

    python3 scripts/generate-third-party-notices.py            # write the file
    python3 scripts/generate-third-party-notices.py --check    # fail when the file differs from what this writes

The binaries (`ib` and the desktop shell) link Rust crates, the desktop window runs a front-end
bundle built from npm packages, and the bundle carries two fonts. Their licences ask that the
licence text and the copyright notices travel with the program, so the installer, the portable
zip and the Linux package ship this file beside LICENSE-APACHE.

What it reads, all of it local:

- `cargo metadata --locked --all-features` of the workspace (the library, `ib` and the desktop
  shell). It follows the normal dependencies from the workspace members, for every target, so the
  Windows-only and Linux-only crates are listed alike; build-only and dev-only dependencies are
  not followed. The licence texts are the LICENSE*, LICENCE*, COPYING*, COPYRIGHT*, NOTICE* and
  UNLICENSE* files at the root of each crate's sources in the Cargo registry, and the files of a
  LICENSES directory there.
- `desktop/ui/node_modules` as `pnpm install --frozen-lockfile` leaves it: the `dependencies` of
  desktop/ui/package.json and theirs, resolved the way Node resolves them. Optional dependencies
  are not followed (they are platform builds of development tools); a peer dependency is followed
  when it is installed.
- The OFL texts of the bundled fonts in desktop/ui/src/assets/fonts/.
- The licence of llama.cpp for the chat template in src/backends/templates/.

Packages with the same licence text (compared with whitespace collapsed) share one copy of it, so
the file stays a size people can read. Line endings are written as LF and the order is sorted, so
the output is the same on Windows and Linux. It names no path of the machine it ran on.
"""
import argparse
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "THIRD-PARTY-NOTICES.txt"
UI = ROOT / "desktop/ui"
FONTS = UI / "src/assets/fonts"
TEMPLATES = ROOT / "src/backends/templates"
FONT_FILES = (
    ("Inter", "InterVariable.woff2", "OFL-Inter.txt"),
    ("Geist Mono", "GeistMono-Variable.woff2", "OFL-Geist.txt"),
)
LICENCE_NAME = re.compile(r"^(licen[cs]e|copying|copyright|notice|unlicense)([-_. ].*)?$", re.IGNORECASE)
RULE = "=" * 78
APACHE_HEADING = "Apache License"
APACHE_TERMS = "TERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION"
APACHE_END = "END OF TERMS AND CONDITIONS"
APACHE_REFERENCE = "[The terms and conditions of the Apache License, Version 2.0: see APACHE LICENSE 2.0 above.]"


class NoticeError(Exception):
    """An input the notices are built from is missing or unreadable."""


def normalized(text):
    """The text with LF line ends, no trailing blanks and no blank lines around it."""
    lines = [line.rstrip() for line in text.replace("\r\n", "\n").replace("\r", "\n").split("\n")]
    while lines and not lines[0]:
        lines.pop(0)
    while lines and not lines[-1]:
        lines.pop()
    return "\n".join(lines)


def licence_files(directory):
    """The licence texts at the root of a package and in its LICENSES directory, as (name, text)."""
    found = []
    candidates = [p for p in directory.iterdir() if p.is_file() and LICENCE_NAME.match(p.name)]
    licenses_dir = directory / "LICENSES"
    if licenses_dir.is_dir():
        candidates += [p for p in licenses_dir.iterdir() if p.is_file()]
    for path in sorted(candidates, key=lambda p: p.relative_to(directory).as_posix().lower()):
        text = normalized(path.read_bytes().decode("utf-8", errors="replace"))
        if text:
            found.append((path.relative_to(directory).as_posix(), text))
    return found


def collapsed(lines):
    """Lines compared as words, so that wrapping and indentation do not matter."""
    return " ".join(" ".join(lines).split())


def apache_parts(text):
    """(before, terms, after) of an Apache-2.0 text as line lists, or None for any other text."""
    lines = text.split("\n")
    stripped = [line.strip() for line in lines]
    if APACHE_TERMS not in stripped or APACHE_END not in stripped:
        return None
    terms, end = stripped.index(APACHE_TERMS), stripped.index(APACHE_END)
    heading = max((i for i in range(terms) if stripped[i] == APACHE_HEADING), default=None)
    if heading is None or end < terms:
        return None
    return lines[:heading], lines[terms + 1:end], lines[end + 1:]


def apache_canonical(apache_text):
    """The terms and the appendix of the Apache License 2.0, from this repository's LICENSE-APACHE."""
    parts = apache_parts(apache_text)
    if parts is None:
        raise NoticeError("LICENSE-APACHE is not the Apache License 2.0 text")
    return collapsed(parts[1]), collapsed(parts[2])


def shortened(text, canonical):
    """The text with the standard Apache terms (and the unfilled appendix) replaced by a reference.

    A package's copy of the Apache License differs from the standard text only in wrapping, so the
    terms are printed once and each package keeps what it adds: a copyright line before the
    licence, a filled-in appendix, an exception such as LLVM's after it.
    """
    parts = apache_parts(text)
    if parts is None or collapsed(parts[1]) != canonical[0]:
        return text
    before, _, after = parts
    if collapsed(after) == canonical[1]:
        after = []
    return normalized("\n".join([*before, APACHE_REFERENCE, *after]))


def cargo_packages():
    """Every crate a workspace member reaches through normal dependencies, as package records."""
    command = ["cargo", "metadata", "--locked", "--format-version", "1", "--all-features"]
    try:
        result = subprocess.run(command, cwd=ROOT, capture_output=True, text=True, encoding="utf-8", check=True)
    except (OSError, subprocess.CalledProcessError) as error:
        raise NoticeError(f"cargo metadata failed: {getattr(error, 'stderr', '') or error}") from error
    metadata = json.loads(result.stdout)
    members = set(metadata["workspace_members"])
    by_id = {package["id"]: package for package in metadata["packages"]}
    edges = {node["id"]: node["deps"] for node in metadata["resolve"]["nodes"]}
    seen, stack = set(), list(members)
    while stack:
        current = stack.pop()
        if current in seen:
            continue
        seen.add(current)
        for dep in edges.get(current, []):
            if any(kind["kind"] is None for kind in dep["dep_kinds"]):
                stack.append(dep["pkg"])
    records = []
    for package_id in sorted(seen - members):
        package = by_id[package_id]
        directory = Path(package["manifest_path"]).parent
        records.append({
            "ecosystem": "Rust crate",
            "name": package["name"],
            "version": package["version"],
            "licence": package.get("license") or "(none declared)",
            "texts": licence_files(directory),
        })
    return records


def npm_licence(manifest):
    """The SPDX expression of a package.json, from `license` or the older `licenses` list."""
    value = manifest.get("license")
    if isinstance(value, dict):
        value = value.get("type")
    if not value and isinstance(manifest.get("licenses"), list):
        value = " OR ".join(str(item.get("type", item)) if isinstance(item, dict) else str(item)
                            for item in manifest["licenses"])
    return value or "(none declared)"


def resolve_npm(name, start):
    """The directory Node loads `name` from when it is required from the package at `start`."""
    for directory in (start, *start.parents):
        candidate = directory / "node_modules" / name
        if (candidate / "package.json").is_file():
            return candidate.resolve()
        if directory == UI:
            break
    return None


def npm_packages():
    """Every package the production dependencies of desktop/ui reach, as package records."""
    if not (UI / "node_modules").is_dir():
        raise NoticeError("desktop/ui/node_modules is missing; run: pnpm --dir desktop/ui install --frozen-lockfile")
    root = json.loads((UI / "package.json").read_text(encoding="utf-8"))
    stack = [(name, UI) for name in root.get("dependencies", {})]
    seen, records = set(), []
    while stack:
        name, requester = stack.pop()
        directory = resolve_npm(name, requester)
        if directory is None:
            if requester == UI:
                raise NoticeError(f"{name} is a dependency of desktop/ui but is not installed")
            continue
        if directory in seen:
            continue
        seen.add(directory)
        manifest = json.loads((directory / "package.json").read_text(encoding="utf-8"))
        records.append({
            "ecosystem": "npm package",
            "name": manifest["name"],
            "version": manifest["version"],
            "licence": npm_licence(manifest),
            "texts": licence_files(directory),
        })
        stack += [(dep, directory) for dep in manifest.get("dependencies", {})]
        optional_peers = {k for k, v in manifest.get("peerDependenciesMeta", {}).items() if v.get("optional")}
        stack += [(dep, directory) for dep in manifest.get("peerDependencies", {}) if dep not in optional_peers]
    return records


def font_records():
    """The bundled fonts with their OFL texts."""
    records = []
    for family, filename, licence in FONT_FILES:
        records.append({
            "ecosystem": "font",
            "name": f"{family} ({filename})",
            "version": "",
            "licence": "OFL-1.1",
            "texts": [(licence, normalized((FONTS / licence).read_text(encoding="utf-8")))],
        })
    return records


def template_records():
    """The chat template taken from llama.cpp with its licence."""
    return [{
        "ecosystem": "chat template",
        "name": "mistralai-NemoChonk.jinja (llama.cpp)",
        "version": "b13465",
        "licence": "MIT",
        "texts": [("LICENSE", normalized((TEMPLATES / "LICENSE").read_text(encoding="utf-8")))],
    }]


def label(record):
    """`name version` as the listing shows a package."""
    return f"{record['name']} {record['version']}".rstrip()


def section(title, intro, records, extra=None):
    """A titled list of packages with their licences, or nothing when there are none."""
    if not records:
        return []
    out = [RULE, title, RULE, "", *intro, *([""] if intro else [])]
    for record in records:
        out.append(f"  {label(record)}  [{record['licence']}]")
        if extra:
            out.append(f"    {extra(record)}")
    return [*out, ""]


def render(records, apache_text):
    """The notices file: a header, the package list, then each distinct licence text once."""
    canonical = apache_canonical(apache_text)
    records = sorted(records, key=lambda r: (r["ecosystem"], r["name"].lower(), r["version"]))
    groups = {}
    for record in records:
        for filename, original in record["texts"]:
            text = shortened(original, canonical)
            key = " ".join(text.split())
            group = groups.setdefault(key, {"text": text, "users": []})
            group["users"].append(f"{label(record)} ({filename})")
    out = [
        "THIRD-PARTY NOTICES FOR INFERENCE BRAIN",
        "",
        "Inference Brain is licensed under Apache-2.0 (LICENSE-APACHE).",
        "The programs and the desktop app include the third-party software listed below,",
        "each under its own licence. This file is generated by",
        "scripts/generate-third-party-notices.py; do not edit it by hand.",
        "",
    ]
    for ecosystem in sorted({r["ecosystem"] for r in records}):
        out += section(f"{ecosystem.upper()}S", [], [r for r in records if r["ecosystem"] == ecosystem])
    out += section("PACKAGES THAT SHIP NO LICENCE FILE", [
        "These packages declare the licence named beside them but carry no licence file;",
        "the standard text of that licence applies (see LICENSE-APACHE for Apache-2.0).",
    ], [r for r in records if not r["texts"]])
    mpl = [r for r in records if r["licence"] == "MPL-2.0"]
    out += section("SOURCE CODE OF THE MPL-2.0 PACKAGES", [
        "These crates are used unmodified. Their source code is available from crates.io:",
    ], mpl, lambda r: f"https://crates.io/crates/{r['name']}/{r['version']}")
    out += [RULE, "APACHE LICENSE 2.0", RULE, "", apache_text, ""]
    ordered = sorted(groups.values(), key=lambda g: (g["users"][0].lower(), g["text"]))
    for number, group in enumerate(ordered, start=1):
        out += [RULE, f"LICENCE TEXT {number} of {len(ordered)}, used by:"]
        out += [f"  {user}" for user in sorted(group["users"], key=str.lower)]
        out += [RULE, "", group["text"], ""]
    return "\n".join(out)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--check", action="store_true", help="fail when the file differs from what this writes")
    args = parser.parse_args()
    try:
        apache_text = normalized((ROOT / "LICENSE-APACHE").read_text(encoding="utf-8"))
        text = render(cargo_packages() + npm_packages() + font_records() + template_records(), apache_text)
    except NoticeError as error:
        print(f"error: {error}", file=sys.stderr)
        sys.exit(1)
    if args.check:
        current = OUT.read_bytes().decode("utf-8") if OUT.is_file() else None
        if current != text:
            print(f"{OUT.name} differs from the generator", file=sys.stderr)
            print("run: python3 scripts/generate-third-party-notices.py", file=sys.stderr)
            sys.exit(1)
        print(f"{OUT.name} matches the generator")
        return
    OUT.write_bytes(text.encode("utf-8"))
    print(f"wrote {OUT.name} ({len(text.encode('utf-8'))} bytes)")


if __name__ == "__main__":
    main()
