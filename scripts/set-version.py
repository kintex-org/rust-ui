#!/usr/bin/env python3
"""Set the workspace version in Cargo.toml and Cargo.lock for a beta build.

The release workflow runs this in its checkout only; the change is never
committed. Versions on main belong to release-please.

    python3 scripts/set-version.py 0.2.0-beta.41
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SEMVER = re.compile(r"\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?")


def set_manifest(text: str, version: str) -> str:
    text, count = re.subn(
        r'(?ms)(^\[workspace\.package\]$.*?^version = ")[^"]+',
        lambda match: match[1] + version,
        text,
        count=1,
    )
    if count != 1:
        raise ValueError("no version under [workspace.package] in Cargo.toml")
    dep_section = re.search(
        r"(?ms)^\[workspace\.dependencies\]$\n(.*?)(?=^\[|\Z)",
        text,
    )
    if not dep_section:
        raise ValueError("no [workspace.dependencies] section in Cargo.toml")
    body = dep_section.group(1)
    path_entries = len(re.findall(r'\bpath\s*=\s*"[^"]+"', body))
    if path_entries == 0:
        raise ValueError("no workspace path dependencies found in Cargo.toml")
    updated_body, replaced = re.subn(
        r'(?s)([\w-]+\s*=\s*\{[^}]*\bpath\s*=\s*"[^"]+"[^}]*\bversion\s*=\s*")[^"]+',
        lambda match: match[1] + version,
        body,
    )
    updated_body, replaced_rev = re.subn(
        r'(?s)([\w-]+\s*=\s*\{[^}]*\bversion\s*=\s*")[^"]+("[^}]*\bpath\s*=\s*"[^"]+")',
        lambda match: match[1] + version + match[2],
        updated_body,
    )
    total_replaced = replaced + replaced_rev
    if total_replaced != path_entries:
        raise ValueError(
            f"updated {total_replaced} of {path_entries} workspace path dependencies in Cargo.toml"
        )
    return text[: dep_section.start(1)] + updated_body + text[dep_section.end(1) :]


def set_lock(text: str, version: str) -> str:
    """Workspace members are the packages without a source."""
    head, *packages = text.split("[[package]]\n")
    for index, package in enumerate(packages):
        if not re.search(r"(?m)^source = ", package):
            packages[index] = re.sub(
                r'(?m)^version = "[^"]+"', f'version = "{version}"', package, count=1
            )
    return "[[package]]\n".join([head, *packages])


def main() -> int:
    if len(sys.argv) != 2 or not SEMVER.fullmatch(sys.argv[1]):
        print("usage: set-version.py <major.minor.patch[-pre]>", file=sys.stderr)
        return 2
    for name, update in (("Cargo.toml", set_manifest), ("Cargo.lock", set_lock)):
        path = ROOT / name
        raw = path.read_bytes().decode()
        newline = "\r\n" if "\r\n" in raw else "\n"
        updated = update(raw.replace("\r\n", "\n"), sys.argv[1])
        if newline == "\r\n":
            updated = updated.replace("\n", "\r\n")
        path.write_bytes(updated.encode())
    return 0


if __name__ == "__main__":
    sys.exit(main())
