# Benchmarks

| Path | Package | What it measures |
| --- | --- | --- |
| `bench/perf` | `perf` | Acceptance budgets: scrolling a 10,000-row list, idle CPU, and cold start |
| `bench/bench-rui` | `bench-rui` | App shell scenarios for the Tauri comparison, and the offscreen `pipeline` binary |
| `bench/chat` | `chat` | A streaming Markdown answer in a 1,000-message chat |
| `bench/tauri-react` | – | The Tauri 2 + React counterpart, with its own Cargo workspace |

`python3 bench/run.py` builds both sides of the comparison and prints the
tables; see
[the measurement report](../docs/content/5.reference/benchmark-tauri-react.md).
The other numbers are in
[performance measurements](../docs/content/5.reference/performance.md).

## chat

`cargo run -p chat` opens the chat and streams the long answer. The scenario in
`bench/chat/src/scenario.rs` has a fixed seed: 1,000 messages with stable ids
and a Markdown answer of at least 5,000 words with fenced code, appended at
explicit chunk boundaries. No network or model is involved.

`cargo test -p chat` runs the contract tests in
`bench/chat/tests/streaming_chat.rs`: bounded mounted rows, stable row and
block nodes, follow, release and jump, Markdown and code rendering, text
selection, and the composer. The offscreen benchmark prints one JSON line per
chunk and a summary per scenario:

```bash
cargo run --release -p chat --bin bench_chat             # or: -- short | long
```
