#!/usr/bin/env python3
"""Drives a running rust-ui app exclusively through the inspect MCP API.

Reads URL and session token from the connection file that the app writes
with `RUI_INSPECT=1` (0600), and runs the gate flow as a real client:
tree, query, click on a thread in the sidebar, write and send a message,
screenshot, logs. Python stdlib only.

Usage:
    python3 scripts/inspect_live_flow.py <connection-file> [screenshot.png]
"""

from __future__ import annotations

import base64
import json
import struct
import sys
import urllib.request


def read_connection(path: str) -> tuple[str, str]:
    values: dict[str, str] = {}
    with open(path, "r", encoding="utf-8") as handle:
        for line in handle:
            key, _, value = line.strip().partition("=")
            if key:
                values[key] = value
    url = values.get("url")
    token = values.get("token")
    if not url or not token:
        raise SystemExit(f"connection file {path} does not contain url= and token=")
    return url, token


class Client:
    def __init__(self, url: str, token: str) -> None:
        self.endpoint = url.rstrip("/") + "/mcp"
        self.token = token
        self.next_id = 1

    def rpc(self, method: str, params: dict | None = None) -> dict:
        body = {
            "jsonrpc": "2.0",
            "id": self.next_id,
            "method": method,
            "params": params or {},
        }
        self.next_id += 1
        request = urllib.request.Request(
            self.endpoint,
            data=json.dumps(body).encode("utf-8"),
            headers={
                "Authorization": f"Bearer {self.token}",
                "Content-Type": "application/json",
            },
            method="POST",
        )
        with urllib.request.urlopen(request, timeout=60) as response:
            payload = json.loads(response.read().decode("utf-8"))
        if "error" in payload:
            raise SystemExit(f"JSON-RPC error in {method}: {payload['error']}")
        return payload["result"]

    def call(self, name: str, arguments: dict | None = None) -> dict:
        result = self.rpc(
            "tools/call", {"name": name, "arguments": arguments or {}}
        )
        if result.get("isError"):
            raise SystemExit(f"tool {name} failed: {result}")
        return result

    def text(self, name: str, arguments: dict | None = None) -> str:
        result = self.call(name, arguments)
        for block in result.get("content", []):
            if block.get("type") == "text":
                return block["text"]
        raise SystemExit(f"tool {name} returned no text block")


def query_target(test_id: str) -> dict:
    return {"target": {"kind": "query", "query": {"test_id": test_id}}}


def main() -> int:
    if len(sys.argv) < 2:
        raise SystemExit(__doc__)
    url, token = read_connection(sys.argv[1])
    screenshot_path = sys.argv[2] if len(sys.argv) > 2 else "/tmp/rui-live-flow.png"
    client = Client(url, token)

    init = client.rpc(
        "initialize",
        {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "inspect-live-flow", "version": "0"},
        },
    )
    print(f"initialize: {init['serverInfo']['name']} {init['protocolVersion']}")

    # 1. Read the tree.
    tree = json.loads(client.text("tree"))

    def walk(node: dict) -> list[dict]:
        nodes = [node]
        for child in node.get("children", []):
            nodes.extend(walk(child))
        return nodes

    nodes = walk(tree)
    threads = [n for n in nodes if (n.get("test_id") or "").startswith("thread-row-")]
    print(f"tree: {len(nodes)} nodes, {len(threads)} thread rows")
    if len(threads) < 2:
        raise SystemExit("fewer than two thread rows in the sidebar")

    def subtree_text(node: dict) -> str:
        parts = [node["text"]] if node.get("text") else []
        for child in node.get("children", []):
            parts.append(subtree_text(child))
        return "".join(parts)

    def thread_title() -> str:
        current = json.loads(client.text("tree"))
        for node in walk(current):
            if node.get("test_id") == "thread-title":
                return subtree_text(node)
        raise SystemExit("thread-title not in the tree")

    # 2. Query and 3. click on a thread in the sidebar.
    target_thread = threads[1]["test_id"]
    found = json.loads(client.text("query", {"test_id": target_thread}))
    print(f"query {target_thread}: {len(found['elements'])} hits")
    if not found["elements"]:
        raise SystemExit(f"{target_thread} not found")
    before = thread_title()
    client.call("click", query_target(target_thread))
    after = thread_title()
    print(f"click {target_thread}: thread title from {before!r} to {after!r}")
    if before == after:
        raise SystemExit("the click on the thread did not change the selection")

    # 4. Write and send a message.
    client.call("click", query_target("composer"))
    client.call("type", {"text": "Hello from the gate test"})
    draft = json.loads(client.text("query", {"test_id": "composer"}))
    draft_value = draft["elements"][0].get("value") if draft["elements"] else None
    print(f"type: composer content {draft_value!r}")
    if draft_value != "Hello from the gate test":
        raise SystemExit("the typed text is not in the composer")
    client.call("click", query_target("send"))
    sent = json.loads(client.text("query", {"text": "Hello from the gate test"}))
    print(f"send: {len(sent['elements'])} hits for the sent message")
    if not sent["elements"]:
        raise SystemExit("the sent message does not appear in the chat")

    # 5. Screenshot.
    shot = client.call("screenshot")
    image = next(b for b in shot["content"] if b.get("type") == "image")
    png = base64.b64decode(image["data"])
    with open(screenshot_path, "wb") as handle:
        handle.write(png)
    width, height = struct.unpack(">II", png[16:24])
    print(f"screenshot: {width}x{height} PNG written to {screenshot_path}")

    # 6. Logs.
    logs = json.loads(client.text("logs"))
    print(f"logs: {len(logs.get('entries', []))} entries")

    print("FLOW OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
