#!/usr/bin/env python3
"""Checks the dependency budget and the allowed assignment of external crates.

Reads the resolved workspace graph via `cargo metadata --locked` and aborts when:
- the number of external transitive packages exceeds the budget,
- a forbidden crate (`rfd`) appears,
- a workspace member directly depends on an external crate that the
  dependency policy does not allow there.
"""

from __future__ import annotations

import json
import subprocess
import sys
from pathlib import Path

# Upper bound for all external packages in the workspace's transitive hull,
# including multiple versions. As of December 2026: 425 packages.
MAX_TRANSITIVE_DEPENDENCIES = 460

FORBIDDEN_CRATES = {"rfd"}

# Workspace-internal edges that AGENTS.md allows only as optional.
# Checked to keep them optional so they do not pull external crates into
# every build.
ALLOWED_OPTIONAL_INTERNAL_EDGES: dict[str, set[str]] = {
    # Facade -> template comparison, only with feature `hot-reload`;
    # facade -> icon constants, only with feature `icons`;
    # facade -> highlighter, only with feature `code`;
    # facade -> markdown parser, only with feature `markdown`.
    "rui": {"rui-template", "rui-icons", "rui-code", "rui-markdown"},
}

# Directly used external crates and the rui crates they belong to according to
# AGENTS.md and docs/content/5.reference/architecture.md. Anything missing here is a violation.
ALLOWED_EXTERNAL_OWNERS: dict[str, set[str]] = {
    # rui-platform
    "accesskit": {"rui-platform"},
    "accesskit_winit": {"rui-platform"},
    "arboard": {"rui-platform"},
    "block2": {"rui-platform"},
    "muda": {"rui-platform"},
    "objc2": {"rui-platform"},
    "objc2-app-kit": {"rui-platform"},
    "objc2-foundation": {"rui-platform"},
    "png": {"rui-platform"},
    "smithay-client-toolkit": {"rui-platform"},
    "tray-icon": {"rui-platform"},
    "windows": {"rui-platform"},
    "winit": {"rui-platform"},
    "zbus": {"rui-platform"},
    # rui-render
    "image": {"rui-render"},
    "kurbo": {"rui-render"},
    "resvg": {"rui-render"},
    "wgpu": {"rui-render"},
    # rui-text
    "fontique": {"rui-text"},
    "parley": {"rui-text"},
    "skrifa": {"rui-text"},
    "unicode-segmentation": {"rui-text"},
    # rui-layout
    "taffy": {"rui-layout"},
    # rui-markdown
    "pulldown-cmark": {"rui-markdown"},
    # rui-macros, rui-template
    "proc-macro2": {"rui-macros", "rui-template"},
    "quote": {"rui-macros", "rui-template"},
    "syn": {"rui-macros", "rui-template"},
    # Exceptions with multiple allowed users
    "raw-window-handle": {"rui-core", "rui-platform", "rui-render"},
    "serde": {"cargo-rui", "rui-inspect", "rui-test"},
    "serde_json": {"rui-inspect"},
    "getrandom": {"cargo-rui", "rui-inspect"},
    # rui-text fills glyphs and COLR layers with tiny-skia (documented exception).
    "tiny-skia": {"rui-render", "rui-text"},
    "toml": {"cargo-rui", "rui-style"},
}


def fail(message: str) -> None:
    print(f"ERROR: {message}", file=sys.stderr)


def main() -> int:
    root = Path(__file__).resolve().parent.parent
    result = subprocess.run(
        ["cargo", "metadata", "--locked", "--format-version", "1"],
        cwd=root,
        text=True,
        capture_output=True,
        check=False,
    )
    if result.returncode != 0:
        print(result.stderr, file=sys.stderr, end="")
        fail("cargo metadata failed")
        return 1

    metadata = json.loads(result.stdout)
    packages = {package["id"]: package for package in metadata["packages"]}
    workspace_members = set(metadata["workspace_members"])
    resolve = metadata.get("resolve") or {}
    nodes = {node["id"]: node for node in resolve.get("nodes", [])}

    direct_dependencies: dict[str, set[str]] = {
        node_id: {dep["pkg"] for dep in node.get("deps", [])}
        for node_id, node in nodes.items()
    }

    errors: list[str] = []

    # 1. Budget of transitive external packages.
    reachable: set[str] = set()
    stack = list(workspace_members)
    while stack:
        current = stack.pop()
        for dependency in direct_dependencies.get(current, set()):
            if dependency not in reachable:
                reachable.add(dependency)
                stack.append(dependency)
    external = sorted(
        (packages[pid] for pid in reachable if packages[pid].get("source") is not None),
        key=lambda package: (package["name"], package["version"]),
    )

    if len(external) > MAX_TRANSITIVE_DEPENDENCIES:
        errors.append(
            f"Budget exceeded: {len(external)} external transitive packages, "
            f"at most {MAX_TRANSITIVE_DEPENDENCIES} allowed"
        )

    # 2. Forbidden crates must not appear directly or transitively.
    forbidden = sorted(
        {
            packages[package_id]["name"]
            for package_id in reachable
            if packages[package_id]["name"] in FORBIDDEN_CRATES
        }
    )
    for name in forbidden:
        errors.append(f"forbidden crate in the dependency graph: {name}")

    # 3. Each external crate may only be used directly by the allowed rui crates.
    for member_id in sorted(workspace_members):
        member = packages[member_id]["name"]
        external_direct = sorted(
            {
                packages[dep_id]["name"]
                for dep_id in direct_dependencies.get(member_id, set())
                if packages[dep_id].get("source") is not None
            }
        )
        for dependency in external_direct:
            allowed_owners = ALLOWED_EXTERNAL_OWNERS.get(dependency)
            if allowed_owners is None:
                errors.append(
                    f"{member} depends directly on external crate {dependency}, "
                    "which is not assigned to any allowed rui crate"
                )
            elif member not in allowed_owners:
                owners = ", ".join(sorted(allowed_owners))
                errors.append(
                    f"{member} depends directly on external crate {dependency}, "
                    f"allowed are only: {owners}"
                )

    # 4. Documented internal edges must remain optional.
    for member_id in sorted(workspace_members):
        member = packages[member_id]["name"]
        optional_edges = ALLOWED_OPTIONAL_INTERNAL_EDGES.get(member)
        if not optional_edges:
            continue
        for dependency in packages[member_id].get("dependencies", []):
            if dependency["name"] in optional_edges and not dependency.get("optional"):
                errors.append(
                    f"{member} depends non-optionally on {dependency['name']}, "
                    "the edge is only allowed as optional (behind a feature)"
                )

    for error in errors:
        fail(error)

    print(
        f"Transitive external packages: {len(external)} / budget "
        f"{MAX_TRANSITIVE_DEPENDENCIES}"
    )
    print(
        f"Workspace members: {len(workspace_members)}, "
        f"directly used external crates: {len(ALLOWED_EXTERNAL_OWNERS)}"
    )
    if errors:
        return 1
    print("Dependency policy: OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
