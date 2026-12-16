#!/usr/bin/env python3
"""Writes packaging/third-party-licenses.txt: every Rust library built into
Karaoke Star, on Linux and Windows, with its licence texts. Most of them ask
for their notice to travel with the program, so every package carries it.

Run it after changing dependencies:  python3 packaging/third-party.py
"""

import json
import subprocess
import sys
from pathlib import Path

TOP = Path(__file__).resolve().parent.parent
OUT = TOP / "packaging" / "third-party-licenses.txt"
TARGETS = ["x86_64-unknown-linux-gnu", "x86_64-pc-windows-msvc"]
LICENCE_NAMES = ("license", "licence", "copying", "notice", "unlicense")


def metadata(target):
    command = [
        "cargo", "metadata", "--format-version", "1", "--locked",
        "--features", "bundled-sdl", "--filter-platform", target,
    ]
    return json.loads(subprocess.check_output(command, cwd=TOP))


def built_in(target):
    """(name, version) of every package built into the program for a
    target, with the features the packages use (`bundled-sdl` included)."""
    command = [
        "cargo", "tree", "--locked", "--edges", "normal,build", "--features", "bundled-sdl",
        "--target", target, "--prefix", "none", "--format", "{p}",
    ]
    found = set()
    for line in subprocess.check_output(command, cwd=TOP, text=True).splitlines():
        words = line.split()
        if len(words) >= 2 and words[0] != "karaoke-star":
            found.add((words[0], words[1].lstrip("v")))
    return found


def licence_files(package):
    folder = Path(package["manifest_path"]).parent
    files = []
    if package.get("license_file"):
        files.append(folder / package["license_file"])
    for path in sorted(folder.iterdir()):
        if path.is_file() and path.name.lower().startswith(LICENCE_NAMES):
            files.append(path)
    unique = []
    for path in files:
        if path.exists() and path not in unique:
            unique.append(path)
    return unique


def main():
    packages = {}
    for target in TARGETS:
        data = metadata(target)
        by_name = {(p["name"], p["version"]): p for p in data["packages"]}
        for key in built_in(target):
            packages[key] = by_name[key]

    parts = [
        "Karaoke Star is built from these Rust libraries. Each one's licence",
        "follows its name. Fonts, sounds, SDL and FFmpeg are in CREDITS.md.",
        "",
    ]
    missing = []
    for (name, version), package in sorted(packages.items()):
        licence = package.get("license") or "see below"
        parts.append("=" * 76)
        parts.append(f"{name} {version} ({licence})")
        if package.get("repository"):
            parts.append(package["repository"])
        parts.append("=" * 76)
        files = licence_files(package)
        if not files:
            missing.append(name)
            parts.append(f"The crate ships no licence file; its licence is {licence}.")
        for path in files:
            parts.append(f"--- {path.name}")
            parts.append(path.read_text(encoding="utf-8", errors="replace").rstrip())
        parts.append("")
    OUT.write_text("\n".join(parts) + "\n", encoding="utf-8")
    print(f"{len(packages)} libraries written to {OUT.relative_to(TOP)}")
    if missing:
        print("without a licence file: " + ", ".join(missing), file=sys.stderr)


if __name__ == "__main__":
    main()
