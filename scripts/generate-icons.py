#!/usr/bin/env python3
"""Generates the icon constants of crates/rui-icons from a pinned Lucide release.

    python3 -I scripts/generate-icons.py           # download and write
    python3 -I scripts/generate-icons.py --check   # compare with the committed files

`--archive` and `--license` read already downloaded files instead; their hashes
are checked the same way. Builds never run this script: its output is committed.

To update Lucide, change the four constants below and review the diff of the
license file and of the generated constants.

The archive is untrusted. Its SHA-256 must match before it is opened, only
files with a safe name are written to a new temporary directory, and every icon
is rebuilt from an allow-list of elements, attributes and value patterns, so no
text of the archive reaches the Rust source unchecked.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import sys
import tempfile
import urllib.request
import zipfile
from pathlib import Path
from xml.etree import ElementTree

VERSION = "1.94.0"
# Commit of the release tag, for the license text (the icon archive has none).
COMMIT = "4efd7845f98665cbc764c055fa90f3ac526ffc90"
ARCHIVE_SHA256 = "2a80d8b60eb70fb62990c8fe4d36252b793df57ebf7a22da5516aba4ea057c05"
LICENSE_SHA256 = "b495047bd93a9b06913511076f504daba17d5bbeb3e0650f3bb53a4220329c57"

REPOSITORY = "lucide-icons/lucide"
ARCHIVE_URL = (
    f"https://github.com/{REPOSITORY}/releases/download/{VERSION}/lucide-icons-{VERSION}.zip"
)
LICENSE_URL = f"https://raw.githubusercontent.com/{REPOSITORY}/{COMMIT}/LICENSE"

CRATE = Path(__file__).resolve().parent.parent / "crates" / "rui-icons"
GENERATED = CRATE / "src" / "generated.rs"
LICENSE_FILE = CRATE / "assets" / "Lucide-LICENSE.txt"

MAX_DOWNLOAD_BYTES = 16 * 1024 * 1024
MAX_FILE_BYTES = 64 * 1024
MAX_FILES = 20_000

NAME = re.compile(r"[a-z0-9]+(?:-[a-z0-9]+)*")
ENTRY = re.compile(rf"icons/({NAME.pattern})\.(svg|json)")

SVG_NAMESPACE = "{http://www.w3.org/2000/svg}"
ROOT_ATTRIBUTES = {
    "width": "24",
    "height": "24",
    "viewBox": "0 0 24 24",
    "fill": "none",
    "stroke": "currentColor",
    "stroke-width": "2",
    "stroke-linecap": "round",
    "stroke-linejoin": "round",
}

NUMBER = re.compile(r"-?(?:\d+(?:\.\d+)?|\.\d+)")
PATH_DATA = re.compile(r"[Mm][MmLlHhVvCcSsQqTtAaZz0-9 ,.\-]*")
POINTS = re.compile(r"[0-9 ,.\-]+")
FILL = re.compile(r"currentColor|none")

# Allowed elements with their attributes, in output order.
ELEMENTS: dict[str, dict[str, re.Pattern[str]]] = {
    "path": {"d": PATH_DATA, "fill": FILL},
    "circle": {"cx": NUMBER, "cy": NUMBER, "r": NUMBER, "fill": FILL},
    "ellipse": {"cx": NUMBER, "cy": NUMBER, "rx": NUMBER, "ry": NUMBER, "fill": FILL},
    "line": {"x1": NUMBER, "x2": NUMBER, "y1": NUMBER, "y2": NUMBER},
    "polygon": {"points": POINTS, "fill": FILL},
    "polyline": {"points": POINTS, "fill": FILL},
    "rect": {
        "width": NUMBER,
        "height": NUMBER,
        "x": NUMBER,
        "y": NUMBER,
        "rx": NUMBER,
        "ry": NUMBER,
        "fill": FILL,
    },
}

# Names the crate root uses itself.
RESERVED = {"ALL", "LUCIDE_VERSION"}


class GenerateError(Exception):
    """The input does not match what this script accepts."""


def read_input(path: Path | None, url: str, sha256: str) -> bytes:
    """Returns the verified bytes of a local file or a download."""
    if path is not None:
        data = path.read_bytes()
    else:
        with urllib.request.urlopen(url, timeout=60) as response:
            data = response.read(MAX_DOWNLOAD_BYTES + 1)
    if len(data) > MAX_DOWNLOAD_BYTES:
        raise GenerateError(f"{path or url}: larger than {MAX_DOWNLOAD_BYTES} bytes")
    actual = hashlib.sha256(data).hexdigest()
    if actual != sha256:
        raise GenerateError(f"{path or url}: SHA-256 is {actual}, expected {sha256}")
    return data


def unpack(archive: Path, target: Path) -> list[str]:
    """Writes the icon files to `target` and returns the icon names."""
    names: dict[str, set[str]] = {"svg": set(), "json": set()}
    with zipfile.ZipFile(archive) as bundle:
        entries = bundle.infolist()
        if len(entries) > MAX_FILES:
            raise GenerateError(f"archive has {len(entries)} entries")
        for entry in entries:
            if entry.filename == "icons/":
                continue
            match = ENTRY.fullmatch(entry.filename)
            if match is None:
                raise GenerateError(f"unexpected archive entry {entry.filename!r}")
            name, kind = match.groups()
            if name in names[kind]:
                raise GenerateError(f"duplicate archive entry {entry.filename!r}")
            with bundle.open(entry) as source:
                data = source.read(MAX_FILE_BYTES + 1)
            if len(data) > MAX_FILE_BYTES:
                raise GenerateError(f"{entry.filename}: larger than {MAX_FILE_BYTES} bytes")
            names[kind].add(name)
            (target / f"{name}.{kind}").write_bytes(data)
    if not names["svg"] or names["svg"] != names["json"]:
        raise GenerateError("icons and their metadata files do not match")
    return sorted(names["svg"])


def icon_body(name: str, source: str) -> str:
    """Rebuilds the child elements of an icon from the allow-list."""
    if "<!" in source or "<?" in source:
        raise GenerateError(f"{name}: declarations and comments are not allowed")
    root = ElementTree.fromstring(source)
    if root.tag != f"{SVG_NAMESPACE}svg" or root.attrib != ROOT_ATTRIBUTES:
        raise GenerateError(f"{name}: unexpected root element {root.tag} {root.attrib}")
    if (root.text or "").strip():
        raise GenerateError(f"{name}: unexpected text")
    body = []
    for element in root:
        tag = element.tag[len(SVG_NAMESPACE) :]
        allowed = ELEMENTS.get(tag)
        if element.tag != f"{SVG_NAMESPACE}{tag}" or allowed is None:
            raise GenerateError(f"{name}: element {element.tag!r} is not allowed")
        if len(element) or (element.text or "").strip() or (element.tail or "").strip():
            raise GenerateError(f"{name}: unexpected content in <{tag}>")
        for attribute, value in element.attrib.items():
            pattern = allowed.get(attribute)
            if pattern is None or pattern.fullmatch(value) is None:
                raise GenerateError(f"{name}: <{tag}> has {attribute}={value!r}")
        attributes = "".join(
            f' {attribute}="{element.attrib[attribute]}"'
            for attribute in allowed
            if attribute in element.attrib
        )
        body.append(f"<{tag}{attributes}/>")
    if not body:
        raise GenerateError(f"{name}: icon is empty")
    return "".join(body)


def constant_name(name: str) -> str:
    """Maps an icon name to a Rust constant.

    Rust keywords are lower case (except `Self`), so upper-case names never
    collide with them. A leading digit gets the prefix `ICON_`.
    """
    constant = name.replace("-", "_").upper()
    return f"ICON_{constant}" if constant[0].isdigit() else constant


def alias_names(name: str, source: str) -> list[str]:
    metadata = json.loads(source)
    aliases = [alias["name"] for alias in metadata.get("aliases", [])]
    for alias in aliases:
        if not isinstance(alias, str) or NAME.fullmatch(alias) is None:
            raise GenerateError(f"{name}: invalid alias {alias!r}")
    return aliases


def generate(directory: Path, names: list[str]) -> str:
    constants: dict[str, str] = {}

    def claim(name: str) -> str:
        constant = constant_name(name)
        if constant in RESERVED or constant in constants:
            owner = constants.get(constant, "the crate itself")
            raise GenerateError(f"{name}: constant {constant} is already used by {owner}")
        constants[constant] = name
        return constant

    icons = []
    for name in names:
        body = icon_body(name, (directory / f"{name}.svg").read_text(encoding="utf-8"))
        icons.append((name, claim(name), body))
    # Aliases come second, so that an icon always keeps its own name.
    aliases = []
    for name in names:
        metadata = (directory / f"{name}.json").read_text(encoding="utf-8")
        for alias in alias_names(name, metadata):
            aliases.append((alias, claim(alias), constant_name(name)))
    aliases.sort()

    lines = [
        f"// Generated by scripts/generate-icons.py from Lucide {VERSION}. Do not edit.",
        "// License: assets/Lucide-LICENSE.txt",
        "",
        "/// Version of the Lucide release the constants come from.",
        "///",
        "/// # Example",
        "///",
        "/// ```rust",
        "/// assert_eq!(rui_icons::LUCIDE_VERSION.split('.').count(), 3);",
        "/// ```",
        f'pub const LUCIDE_VERSION: &str = "{VERSION}";',
        "",
        "icons! {",
    ]
    for name, constant, body in icons:
        lines.append(f"    /// Lucide icon `{name}`.")
        lines.append(f'    {constant} = "{name}", r#"{body}"#;')
    lines += ["}", "", "aliases! {"]
    for alias, constant, target in aliases:
        lines.append(f"    /// Former name `{alias}` of [`{target}`].")
        lines.append(f'    {constant} = "{alias}", {target};')
    lines += ["}", ""]
    print(f"Lucide {VERSION}: {len(icons)} icons, {len(aliases)} aliases")
    return "\n".join(lines)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--archive", type=Path, help="downloaded icon archive")
    parser.add_argument("--license", type=Path, help="downloaded license file")
    parser.add_argument(
        "--check", action="store_true", help="fail if the committed files differ"
    )
    arguments = parser.parse_args()

    try:
        license_text = read_input(arguments.license, LICENSE_URL, LICENSE_SHA256)
        archive = read_input(arguments.archive, ARCHIVE_URL, ARCHIVE_SHA256)
        with tempfile.TemporaryDirectory(prefix="rui-icons-") as temporary:
            archive_path = Path(temporary) / "archive.zip"
            archive_path.write_bytes(archive)
            directory = Path(temporary) / "icons"
            directory.mkdir()
            generated = generate(directory, unpack(archive_path, directory)).encode()
    except (GenerateError, OSError, ValueError, KeyError, TypeError) as error:
        print(f"ERROR: {error}", file=sys.stderr)
        return 1
    except (ElementTree.ParseError, zipfile.BadZipFile) as error:
        print(f"ERROR: invalid input: {error}", file=sys.stderr)
        return 1

    outputs = {GENERATED: generated, LICENSE_FILE: license_text}
    if arguments.check:
        stale = [path for path, data in outputs.items() if path.read_bytes() != data]
        for path in stale:
            print(f"ERROR: {path} is out of date", file=sys.stderr)
        return 1 if stale else 0
    for path, data in outputs.items():
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
    return 0


if __name__ == "__main__":
    sys.exit(main())
