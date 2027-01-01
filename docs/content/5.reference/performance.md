---
title: "Performance measurements"
order: 9
---

# Performance measurements

This report records the measurable, reproducible performance checks for
acceptance (criteria in [testing/acceptance.md](/reference/acceptance): 120 fps when scrolling, 0 % CPU when idle, cold start under 200 ms).
The measurement app lives in `bench/perf`, the headless contract tests in
`bench/perf/tests/perf.rs`, the measurement interface (`FrameStats`,
`App::on_frame_stats`) in `crates/rui/src/app.rs`.
The comparison against a functionally equivalent Tauri 2 + React app is in
`/reference/benchmark-tauri-react` (runner `bench/run.py`, app `bench/tauri-react/`).

## Measurement environment

- MacBook Pro (Mac18,1), Apple M6 (12-core GPU, Metal 4), 32 GB RAM,
  macOS 27.3 (Build 26C60)
- Built-in Liquid Retina XDR Display (ProMotion); the measured frame
  interval of ≈ 8.3–8.5 ms corresponds to a display cadence of ≈ 120 Hz
- Release build: `cargo build --release -p perf`
- All windowed measurements are taken with a visible window; the values
  fluctuate with the system load (parallel builds on the machine change
  them noticeably).

## Measured quantities

`App::on_frame_stats` delivers per rendered frame (`crates/rui/src/app.rs`):

- `interval`: wall time between the start of this frame and the start of
  the previous one. Includes the waiting time for the display cadence
  (VSync).
- `work`: time in the frame itself — tree update, layout, paint, platform
  updates and render submission, measured before application frame
  handlers. Under VSync it also includes blocking waiting time in the
  render submission (present backpressure), see interpretation below.
- `wakeups`: cumulative number of event-loop wakeups since loop start.

Percentiles (p95, p99) use the nearest-rank method over sorted samples.

## Modes of the measurement app

Invocation: `./target/release/perf <mode> [parameter]` (mode also via
`PERF_MODE`, parameter via `PERF_FRAMES`/`PERF_SECONDS`). Each mode
outputs one JSON line on stdout.

- `scroll [frames]` (default 240): programmatically scrolls one row per
  frame through the virtualized list with 10,000 rows (text + badge, row
  height 32 px, overscan 3) and outputs mean/p95/p99/max of `interval`
  and `work`. The first frame (mount of the initial window) is warmup
  and does not flow into the statistics.
- `idle [seconds]` (default 5): waits after a 3 s settle phase (window
  opening lifecycle events of the Window Server) `seconds` without input
  and counts rendered frames and wakeups in the idle window. The process
  does not measure CPU time itself (std has no portable CPU time API, no
  new dependency allowed); it is measured externally via `ps` (see
  below).
- `startup`: time from process start to the first rendered frame, then
  exit.
- `spinner [frames]` (default 600): turns one small ring beside a static
  grid of cards (`PERF_CARDS`, default 64) and outputs the frame interval,
  the phases of the frame (tree, plan, upload, acquire, submit), the CPU time
  of the process, and on macOS the GPU time of the process and of the window
  server.
- `watch [seconds]` (default 20): shows the same view and prints per second
  the drawn frames, the CPU time and the GPU time, so that hiding,
  minimizing or covering the window by hand shows its effect.

## Measurement results

### Scrolling (windowed, release, 600 frames, 3 runs)

| Run | interval mean | interval p95 | interval p99 | interval max | work mean | work p95 | work max |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | 8.417 ms | 8.953 ms | 12.108 ms | 53.134 ms | 8.276 ms | 8.695 ms | 20.821 ms |
| 2 | 8.402 ms | 8.593 ms | 9.917 ms | 55.308 ms | 8.245 ms | 8.459 ms | 20.898 ms |
| 3 | 8.425 ms | 9.009 ms | 10.215 ms | 66.019 ms | 8.226 ms | 8.888 ms | 25.199 ms |

Command: `./target/release/perf scroll 600`

Interpretation: The mean frame interval of ≈ 8.40–8.43 ms corresponds to
≈ 119 fps and thus lies practically on the display cadence of 120 Hz
(8.33 ms) — the app holds the cadence, the "120 fps" budget is just
barely met on average. p95/p99 lie with 8.6–12.1 ms above one interval:
occasional frames take longer (a suspended VSync), max values of
53–66 ms are individual hiccups (Window Server/scheduler), not
systematic dropouts.

The `work` time measured in the window (mean ≈ 8.3 ms) is **not** the
pure CPU work: it includes the blocking waiting time for presentation in
the render submission (present backpressure) and therefore approaches
the frame interval under VSync. The display-independent pipeline work is
shown by the headless measurement:

### Scrolling (headless, release, pure pipeline without presentation)

Command: `cargo test --release -p perf --test perf -- --ignored --nocapture`
(test `scroll_frame_time_rough_check`, 120 scroll steps of one row each)

| Run | mean | p95 | max |
| --- | --- | --- | --- |
| 1 | 523 µs | 854 µs | 1.59 ms |
| 2 | 302 µs | 378 µs | 0.67 ms |
| 3 | 252 µs | 355 µs | 0.46 ms |

One scroll step (scroll request to settle, incl. all frames) costs on
average 0.25–0.52 ms — roughly one order of magnitude under the
8.33 ms budget per frame at 120 fps. The bottleneck when scrolling is
thus not the UI pipeline, but the presentation (VSync). The first run
contains warm-up effects (text shaping caches), hence the higher mean.

Additionally, the headless contract tests check
(`bench/perf/tests/perf.rs`, run in `cargo test --workspace` with):

- `scrolling_mounts_only_the_visible_window`: with 10,000 rows, at most
  40 rows remain mounted (visible + overscan), also in the middle of the
  list and at the end; the tree holds under 1000 nodes instead of
  10,000-row nodes.
- `scroll_frame_work_is_independent_of_list_length`: 100 rows and 10,000
  rows mount exactly the same number of rows (21) and nodes (156), and
  one scroll step redraws exactly the same number of nodes in both cases
  (94) — the frame work is independent of the list length.

### Idle (windowed, release, 5 s idle window after 3 s settle, 3 runs)

| Run | frames_total | frames_during_idle | wakeups_total |
| --- | --- | --- | --- |
| 1 | 4 | 0 | 5 |
| 2 | 3 | 0 | 4 |
| 3 | 3 | 0 | 4 |

Command: `./target/release/perf idle 5`

In all runs the pipeline renders **0 frames** in the 5 s idle window;
the only frames are the initial frame, the arming frame (publishes the
timer as `next_wakeup`), and the timer exit frame. The wakeups (4–5)
come from the start and the end timer.

CPU time measured externally (command: start the process in the
background, `ps -p <PID> -o time=` at two points in time in the idle
window):

```
t=4s:  0:00.17
t=7.5s: 0:00.17   (difference < 10 ms over 3.5 s, ps resolution 10 ms)
```

The cumulative CPU time remains constant in the idle window — below the
measurement accuracy of `ps` (10 ms) thus < 0.3 % CPU. Together with
0 frames and 4 wakeups, the "0 % CPU when idle" budget is met.

Honest limitation: In the first ≈ 3 s after opening a window, the
Window Server delivers lifecycle events (opening animation, expose,
focus); each event marks the tree dirty and produces exactly one frame.
These frames are reactions to real window events, not the pipeline
running on its own — therefore the idle measurement window only begins
after the settle phase. Without a settle phase, the mode counts 0 to
~140 such event frames depending on the system load. The strict
contract "no `next_wakeup`, no new frame with an unchanged tree" is
additionally tested headless
(`idle_tree_renders_no_frames_and_reports_no_wakeup`,
`pending_timer_arms_a_wakeup_and_returns_to_idle`).

### Cold start (windowed, release, process start to first frame)

Command: `./target/release/perf startup` (5 runs in a quiet phase, plus
observations under load)

| Run | startup_ms | first_frame_work_ms |
| --- | --- | --- |
| 1 | 226.9 | 13.4 |
| 2 | 180.3 | 11.6 |
| 3 | 184.6 | 14.0 |
| 4 | 166.0 | 10.5 |
| 5 | 178.5 | 12.2 |

Further observations: quiet series earlier 129–182 ms; under load
(parallel builds) 216–312 ms; very first run after a fresh build (cold
caches) 405 ms.

Interpretation: The "cold start under 200 ms" budget is usually met in a
quiet phase with warm caches (166–227 ms, individual runs above), under
load and with cold caches it is missed. Root cause analysis (temporary
instrumentation, not in the code): The first frame itself only costs
≈ 10–14 ms. The rest is shared between

- system font discovery in the text system (`ParleyTextSystem::new`,
  system fonts are the app default): 40–78 ms,
- GPU initialization (`WgpuRenderer::try_new`, adapter + device):
  ≈ 29–155 ms, strongly load-dependent,
- process start/dyld, view mount, window creation, and event-loop
  start: the remaining rest.

### Startup optimization: before/after (implemented)

Both proposals are implemented (details in `/reference/architecture`,
section "Parallel start"):

1. **Font discovery in parallel:**
   `ParleyTextSystem::start_with_system_fonts()`
   builds the font store incl. system font scan on a background thread;
   `App::run` joins it before `mount_view`. Determinism test in
   `crates/rui-text/tests/text_system.rs`
   (`background_font_build_shapes_identically_to_synchronous_build`):
   same shaping result as the synchronous build.
2. **GPU init overlapped:** `WgpuRenderer::try_new` runs on a
   background thread (`WgpuRenderer` is `Send`, verified by compiling)
   and is only joined at the first `redraw` — the initialization thus
   overlaps platform setup, font scan, mount, and window creation.
   Window creation remains in the UI thread in the event loop (winit
   requirement). Error-case tests in `crates/rui/src/app.rs`
   (`join_pending_renderer_maps_errors_to_messages`,
   `ensure_renderer_failure_records_error_and_closes_window`).

A/B measurement directly one after another on the same machine, same
method (`./target/release/perf startup`, release). The machine was
permanently loaded by parallel builds of other worktrees (load average
19–31 on 12 cores); "under load" additionally 6 `yes` processes.
Before/after were alternately rebuilt and measured:

| Condition | Before | After |
| --- | --- | --- |
| Cold first run after build | 220 ms | 116 ms |
| Ambient (5–6 runs) | 186–248 ms, mean ≈ 213 ms | 138–163 ms, mean ≈ 150 ms |
| Under load (6 `yes`) | 240–312 ms, mean ≈ 282 ms | 108–151 ms, mean ≈ 124 ms |

In addition, the before series measured earlier on a quieter machine
(166–227 ms) and under strong load 216–488 ms. After the optimization,
every measured run lies under the 200 ms budget; before, it was missed
under load and with cold caches. The remaining startup time is
distributed across process start/dyld, platform and event-loop start,
window creation, and the first frame (≈ 11–14 ms) — the two
parallelized phases (font scan, GPU init) now lie largely outside the
critical path.

## M5 acceptance run 2026-12-18 (integrated state 454a102 + acceptance changes)

Post-merge measurement series on the same machine (Mac18,1, M6,
macOS 27.3, 120 Hz display), quiet phase (load average ≈ 2.7), warm
caches, release build of the entire workspace. Method as above; raw
values as JSON lines of the measurement app.

### Scrolling (windowed, release, 600 frames, 3 runs)

| Run | interval mean | interval p95 | interval p99 | interval max | work mean |
| --- | --- | --- | --- | --- | --- |
| 1 | 8.335 ms | 9.278 ms | 9.556 ms | 13.138 ms | 8.265 ms |
| 2 | 8.334 ms | 9.181 ms | 9.370 ms | 11.728 ms | 8.268 ms |
| 3 | 8.334 ms | 9.128 ms | 9.321 ms | 11.479 ms | 8.269 ms |

Command: `./target/release/perf scroll 600`. Mean 8.334 ms = 120.0 fps
on the 120 Hz display; the max values (11.5–13.1 ms) lie under the
earlier series (53–66 ms). Headless cross-check in release
(`cargo test --release -p perf --test perf -- --ignored --nocapture`):
scroll step mean 322.5 µs, p95 440.3 µs, max 518.6 µs.

### Idle (windowed, release, 5 s idle after 3 s settle, 2 runs)

Both runs: `frames_during_idle: 0`, `wakeups_total: 4`. CPU externally
via `ps`: 0:00.12 → 0:00.13 resp. 0:00.11 → 0:00.12 — increase of
10 ms over 3.5 s, exactly one `ps` resolution step, thus ≤ 0.3 % CPU
(measurement limit, see below).

### Cold start (windowed, release, 5 runs)

| Run | 1 | 2 | 3 | 4 | 5 |
| --- | --- | --- | --- | --- | --- |
| startup_ms | 90.5 | 80.6 | 80.6 | 81.6 | 81.1 |
| first_frame_work_ms | 7.9 | 8.0 | 7.9 | 7.8 | 7.9 |

All runs clearly under the 200 ms budget; for comparison the earlier
series above (166–227 ms quiet, 216–312 ms under load). The scatter
with system load and cache state remains the dominant influencing
factor — the budget statement applies to quiet phases with warm caches.

The criteria-related interpretation is in
[acceptance](/reference/acceptance).

## Pipeline optimization 2026-12-18 (before/after)

Windowed measurements depend on the display cadence and do not show how
much work a frame really costs. The binary `pipeline` in `bench/bench-rui`
therefore measures without a window: it drives the shell UI at
1200 × 800 and scale 2 through event processing, tree update, layout,
paint, and render submission into an offscreen texture. It waits for the
GPU outside the measured time.

Mean wall time per frame on the UI thread, median of 3 alternating runs
with 400 frames (with `switch-*` 20 switches); before is commit
`be241f2`:

| Scenario | Action | Before | After | Factor |
| --- | --- | --- | --- | --- |
| `scroll-list` | scroll list | 425 µs | 218 µs | 1.9× |
| `scroll-dashboard` | scroll dashboard | 848 µs | 355 µs | 2.4× |
| `scroll-detail` | scroll detail text | 533 µs | 199 µs | 2.7× |
| `hover-list` | hover in the list | 189 µs | 99 µs | 1.9× |
| `hover-dashboard` | hover in the dashboard | 748 µs | 224 µs | 3.3× |
| `hover-detail` | hover in the detail text | 363 µs | 107 µs | 3.4× |
| `typing` | typing | 521 µs | 271 µs | 1.9× |
| `filter` | filter list | 624 µs | 512 µs | 1.2× |
| `switch-form` | switch to form | 893 µs | 655 µs | 1.4× |
| `switch-dashboard` | switch to dashboard | 3,899 µs | 2,788 µs | 1.4× |
| `switch-detail` | switch to detail text | 2,225 µs | 1,746 µs | 1.3× |
| `dialog-open` | open dialog | 1,670 µs | 751 µs | 2.2× |
| `animation` | animate 100 boxes | 1,616 µs | 220 µs | 7.3× |

The runs of one scenario scatter by at most roughly 10 %, mostly under
3 %.

### Found bottlenecks

- **Offscreen pass per semi-transparent box:** Every group with opacity
  under 1 received its own texture and its own render pass. A single
  borderless `Quad` is now drawn directly with adjusted fill color.
- **Too broad restyling:** Every change of hover, active, or focus
  re-resolved the styles of whole subtrees. Now it only affects nodes
  whose state or `group-hover` has changed.
- **Accessibility tree rebuilt per frame:** It is now updated
  incrementally; when scrolling, only the bounds change.
- **Copies when drawing:** display lists, scenes, and computed styles
  are moved or shared instead of copied.
- **Text fields shaped their text multiple times per keystroke:** Every
  new width triggered a shaping, even when it changes nothing for
  single-line, left-aligned text.
- **SipHash for internal IDs:** `rui_core::hash` provides a faster
  hasher for keys that do not come from outside.

### Effect in the window

Frame rate and latency remain at the display cadence (interval
≈ 8.33 ms). Measurably, the CPU time of the whole process decreases
(`/usr/bin/time -p`, user + sys, including start):

| Mode | Before | After | Runs |
| --- | --- | --- | --- |
| `perf scroll 600` | 2.08 s | 1.71 s | 3 (median) |
| `bench-rui typing` | 2.69 s | 1.81 s | 2 (mean) |
| `bench-rui animation` | 2.48 s | 0.77 s | 2 (mean) |
| `bench-rui mount-unmount` | 0.79 s | 0.65 s | 2 (mean) |

With `animation`, 2 frames per run were dropped before, none after.
Cold start (79–94 ms) and idle (0 frames) are unchanged.

### Remaining costs

- The first build-up of a screen is with 0.7–2.8 ms the most expensive
  frame; there, layout and the first text shaping dominate.
- With `filter`, roughly 0.3 ms are spent on the example app itself,
  which searches 10,000 rows at every step.

## Small animation in a large app 2026-12-25 (before/after)

A single `animate-spin` icon used to keep the main thread busy in proportion
to the size of the app, not to the size of the change. The binary
`spinner_frame` in `bench/perf` measures this directly: `busy_app_view`
builds about 5,000 nodes in the main tree plus 1,200 nodes of closed dropdown
menus in the overlay root (6,308 nodes in total), one spinning icon, and draws
into an offscreen texture through `render_window_to_texture`, so partial
redraws are active. The GPU is drained outside the measured time. All values
are mean microseconds per frame on the main thread, split into `tree`
(`UiTree::frame`) and `render` (planning, uploads, encoding, submission).

The machine used for these measurements is shared, so single runs scatter by
up to several hundred percent. Every comparison below therefore alternates
between two separately built binaries and reports medians of several pairs.

| Step | Change | tree | render | total |
| --- | --- | --- | --- | --- |
| Baseline `4acfae9` | benchmark only | 632 µs | 1,445 µs | 2,084 µs |
| `a041c29` | node list per root cached by structure revision | 431 µs | 1,445 µs | 1,800 µs |
| `5b9a152` | dirty nodes tracked in a list instead of full scans | 279 µs | 1,195 µs | 1,474 µs |
| `d83d0cd` | empty overlay layers skipped, scene diff with common prefix | 201 µs | 1,195 µs | about 1,400 µs |
| Step 4 | damage computed before planning, planning skips undamaged items | see below | see below | see below |
| Step 5 | surfaces damage only what changed | see below | see below | see below |

Step 4, median of 4 alternating pairs with 200 frames each, before is
`d83d0cd`:

| Scenario | tree before | tree after | render before | render after | total before | total after |
| --- | --- | --- | --- | --- | --- | --- |
| `busy-menus` (closed menus) | 286 µs | 158 µs | 1,908 µs | 403 µs | 2,194 µs | 561 µs |
| `busy-plain` (no menus) | 205 µs | 226 µs | 1,662 µs | 574 µs | 1,867 µs | 802 µs |
| `busy-menu-open` | 390 µs | 256 µs | 1,754 µs | 352 µs | 2,146 µs | 607 µs |
| `busy-overlay-spin` (spinner in the overlay) | 92 µs | 94 µs | 573 µs | 228 µs | 666 µs | 322 µs |

Step 5 lets scenes with surfaces redraw partially. A painted surface bumps
its version only when it repaints, is resized, or is removed; a manually
registered texture damages its own bounds in every frame, because the renderer
cannot compare its content. Before, any surface in the scene forced a full
redraw. Median of 4 alternating pairs with 200 frames each, before is the
step 4 renderer with the same benchmark:

| Scenario | render before | render after | total before | total after |
| --- | --- | --- | --- | --- |
| `busy-surface` (static painted surface) | 2,334 µs | 612 µs | 2,659 µs | 899 µs |
| `busy-surface-repaint` (repaint every frame) | 2,614 µs | 2,616 µs | 2,970 µs | 2,996 µs |

### Repainted surfaces and window CPU

At `a86973a` a repaint still invalidated the entire window. Tracking the
last surface version seen by each window lets the scene diff limit damage to
the changed surface. Four alternating pairs of 200 frames each gave these
medians against `a86973a` (microseconds per frame). The p95 columns report
the median of the four runs' 95th percentiles for total time.

| Scenario | tree before / after | render before / after | total before / after | p95 before / after |
| --- | --- | --- | --- | --- |
| `busy-surface` | 256 / 243.5 | 583 / 574.5 | 838.5 / 818.5 | 1,211.5 / 1,183.5 |
| `busy-surface-repaint` | 397.5 / 260.5 | 2,702 / 673 | 3,083 / 956.5 | 4,642.5 / 1,177 |

With 420 cards and no menus, `spinner_frame` counted 4,627 main nodes and
zero overlay nodes. Adding 40 closed menus produced 5,107 main nodes and
1,201 overlay nodes. The mounted menu contents account for 30 nodes per menu
plus one shared overlay root in this fixture.

In a real 1,200 × 800 window, `PERF_CARDS=420 ./target/release/perf spinner 360`
measured median process CPU of 18.45% at `bc72911` and 9.32% after the
optimizations, at about 120 fps in both builds (four alternating pairs).
This benchmark uses static cards and a spinner. Process CPU includes worker
threads and cannot establish the main thread utilization of another app.

A profile with symbols showed why planning less helps so much: the draw runs
of a frame merge thousands of instances, and cutting a run to the damage only
narrows its scissor rectangle, not its instance range. The CPU cost of
`CommandEncoder::finish` scales with the instance count, so skipping
undamaged items during planning reduces planning, uploads, and command
encoding at once. Measurements that skipped instance buffer writes alone or
reduced only the recorded passes did not move the submit cost.

## Reproduction

```bash
cargo build --release -p perf
./target/release/spinner_frame 200 busy-surface
PERF_CARDS=420 ./target/release/perf spinner 360
./target/release/perf scroll 600     # scrolling, windowed, VSync-bound
./target/release/perf idle 5         # idle, windowed
./target/release/perf startup        # cold start, windowed
# CPU time when idle, externally:
./target/release/perf idle 5 & PID=$!; sleep 4; ps -p $PID -o time=; sleep 3.5; ps -p $PID -o time=; wait $PID
# Pure pipeline work without presentation (headless, release):
cargo test --release -p perf --test perf -- --ignored --nocapture
# Time per frame by scenario, without window ([frames] [scenario prefix]):
cargo run --release -p bench-rui --bin pipeline -- 400
# Headless contract tests (run in the normal test suite with):
RUI_REQUIRE_GPU=1 cargo test -p perf
```

## Measurement accuracy and limits

- All times are wall times (`std::time::Instant`) on the UI thread;
  individual measurements have microsecond resolution, but the values
  scatter significantly with system load (see startup series).
- `interval` is bound to the display cadence (VSync); on a 120 Hz
  display it cannot fall below ≈ 8.33 ms. `work` contains present
  backpressure under VSync and is then not a pure CPU measure — the
  headless measurement serves that purpose.
- The external CPU time via `ps` has 10 ms resolution; "0 % CPU" is
  thus evidenced as "< 10 ms CPU increase in the measurement window",
  not as an exact zero.
- Startup measures until completion of the first render call; the
  actual presentation (buffer swap) can complete somewhat later due to
  VSync.
- Windowed measurements require a visible window and a GPU adapter; the
  headless tests skip themselves without an adapter, unless `CI` or
  `RUI_REQUIRE_GPU` is set.


## Streaming chat benchmark

The streaming-chat acceptance scenario lives in
`bench/chat/src/scenario.rs` and is shared by the window app
(`cargo run -p chat`), the headless contract tests
(`bench/chat/tests/streaming_chat.rs`) and the offscreen benchmark
binary `bench_chat`. The scenario has 1,000 messages with stable ids and a
streamed Markdown answer with fenced code blocks; the long variant has 6,149
words in 108 explicitly bounded chunks (seed `6840335469300290049`), the short
variant 584 words in 11 chunks. `ScenarioSession` provides `append`, `finish`
and `reset`; the benchmark drives the same `app_view` through Taffy, Parley
and wgpu at 1200×800 scale 2 without presenting.

Command: `cargo run --release -p chat --bin bench_chat` (or
`cargo run --release -p chat --bin bench_chat -- long`). It prints one
JSON line per measured chunk/finish plus a summary per scenario. Each chunk
line contains scenario size, chunk index, shown words, frame count, mounted
rows/nodes, event/tree/render/frame timings and follow/at-end/offset
observations.

### Measured results (current host, macOS, release, offscreen)

These numbers were measured while the chat was part of the former
`agent-desktop` app, with its sidebar mounted next to the chat. `bench/chat`
contains only the chat view, so node counts and frame times of new runs are not
directly comparable.

Final run (2026-12-20, no visible window, no VSync/display claim). `event_us`
includes the reactive operation and effect flush, `tree_us` is
`UiTree::frame` (style, layout, paint, accessibility), and `render_us` covers
`render_to_texture` submission plus the `device.poll(wait_indefinitely)` GPU
completion wait. `frame_us` is the sum event + tree + render per frame.

```json
{"type":"summary","scenario":"short","seed":6840335469300290049,"messages":1000,"answer_words":584,"chunks":11,"initial_settle_frames":2,"early":{"from_chunk":0,"to_chunk":3,"frame_us_mean":5156.3,"tree_us_mean":805.3,"render_us_mean":4323.7,"frame_us_p95":7330.3},"late":{"from_chunk":7,"to_chunk":10,"frame_us_mean":3959.7,"tree_us_mean":929.0,"render_us_mean":3005.4,"frame_us_p95":6221.7},"late_over_early_frame":0.77}
{"type":"summary","scenario":"long","seed":6840335469300290049,"messages":1000,"answer_words":6149,"chunks":108,"initial_settle_frames":2,"early":{"from_chunk":0,"to_chunk":3,"frame_us_mean":3027.0,"tree_us_mean":571.9,"render_us_mean":2441.2,"frame_us_p95":4384.5},"late":{"from_chunk":104,"to_chunk":107,"frame_us_mean":10295.4,"tree_us_mean":7366.4,"render_us_mean":2622.5,"frame_us_p95":18612.2},"late_over_early_frame":3.40}
```

Representative chunk observations: early long chunk 0 (`shown_words` 56,
9 mounted rows, 539 nodes, `event_us` 27.8, `tree_us` 481.9, `render_us`
2605.1, `frame_first_us` 4115.6, following/at_end true, offset = max_offset
95477.00) versus late long chunk 105 (`shown_words` 6075, 4 mounted rows, 7914
nodes, `event_us` 707.9, `tree_us` 7383.5, `render_us` 2588.2,
`frame_first_us` 17383.6, offset = max_offset 119625.50). The mounted row
window stays bounded (4–9 rows) while the tree grows only with the rendered
blocks of the single answer row.

### Found and fixed bottleneck (registry Markdown)

The first run exposed growth in the reactive update path:
`event_us` reached 15.5–16.7 ms on late long chunks and the late long summary
was `frame_us_mean: 15651.7` (`tree_us_mean: 7306.8`). Cause: the copied
registry Markdown item cloned the entire `Vec<TopBlock>` document for every
block on each update (`blocks.get()` in the id list and per-block content and
code-source bindings), and its source effect reset the block list even when
source/streaming state had not changed. The block list is now read through
`Signal::with` per touched block, code block source/language closures clone
only their own code block, and unchanged effect runs return early
(`registry/items/markdown.rs`). The first post-fix offscreen run (before the
GPU wait was moved into the render timing) had late long `event_us` around
0.45–0.71 ms and `frame_us_mean: 7407.5`.

### Remaining scaling blockers

Reactive path: this is improved but still not demonstrated linear in changed
text. On each streaming update the id list still collects every block id, and
each mounted block content closure and code-source lookup scans the full block
list (`ids` is O(B), each per-block lookup is O(B), so lookups are O(B²) across
mounted blocks) while cloning only the matching block. Measured late long
`event_us` is still ~0.45–0.71 ms versus ~0.03 ms early and grows with the
block count; incremental block indexing would be needed to make this path
independent of total block count.

Root layout/paint: the remaining dominant late long-answer cost is tree
layout/paint. The registry Markdown item documents that a changed block marks
its ancestors and root layout dirty and the engine has no block-local layout
or paint invalidation, so each append lays out the growing set of blocks in
the answer row (8,013 nodes at 6,149 words, late `tree_us_mean` 7366.4,
`frame_first_us` 15.9–17.4 ms, `frame_us_p95` 18.6 ms; the mean across the
append and follow-settle frames is 10.3 ms with render including the GPU
wait). The late long append frame exceeds one 8.33 ms 120 Hz frame on this
host. No 120 Hz visible-window claim is made; fixing this would require
block-local layout/paint invalidation in the shared engine.

## Small animation in a large static window 2026-12-23

One ring turns beside 64 static cards at 1200 × 800 and scale 2 on the 120 Hz
display of the machine above. Commands: `./target/release/perf spinner 480`
with the window visible, and `perf watch` for hidden windows. The builds before
and after a step ran alternately; the load average was 11 to 17 on 12 cores
because of builds in other worktrees, so only values of the same series are
comparable. GPU time comes from the counters of the graphics driver in `ioreg`,
CPU time from `ps`.

### Where the time goes

Before the changes a frame took 8.30 ms, of which 7.4 to 7.5 ms were spent
waiting in `get_current_texture`. With `PERF_CARDS=0`, where nearly nothing is
submitted, the wait was longer (8.0 ms), not shorter. So the wait is the
backpressure of the display: winit delivers a requested redraw at once, and the
UI thread runs ahead until no drawable is free. Submitting the whole window
costs GPU and CPU time but does not cause the wait.

### Steps

Mean of three runs each, 64 cards; before and after are from the same series.

| Step | Value | Before | After |
| --- | --- | --- | --- |
| Hidden window draws nothing | frames per second | 120 | 0 |
| | CPU time per second | 140–200 ms | 0–30 ms |
| | GPU time per second | 110–370 ms | 0 ms |
| Redraw only the damage | GPU of the process | 32.2 % | 6.9 % |
| | GPU of the window server | 34.7 % | 23.6 % |
| | submit | 0.38 ms | 0.28 ms |
| | CPU of the process | 14.9 % | 14.0 % |
| Upload only the changed range | upload | 0.087 ms | 0.032 ms |
| | CPU of the process | 13.3 % | 10.9 % |
| Pace redraws by the display link | wait for a drawable | 7.94 ms | 0.009 ms |
| | frames per second | 120.5 | 119.9 |
| | CPU of the process | 9.0 % | 8.4 % |

The hidden-window row covers animation-only load: an infinite spinner still
causes zero hidden paints. Real input, state, and tree-changing timer work
presents the new image at most every 250 ms, and a finite transition started by
such work continues to its final value. Caret blink and bare redraw requests do
not cause hidden paints.

A frame in which nothing but an animation runs also skips the work that an
idle frame skips: style resolution, the accessibility update, and the resize
check. `UiTree::frame` alone, headless, median of two alternating runs
(`animation_frame_time_rough_check` in `bench/perf/tests/perf.rs` repeats it):

| Cards | Nodes, about | Before | After |
| --- | --- | --- | --- |
| 64 | 850 | 43 µs | 23 µs |
| 256 | 3,300 | 176 µs | 91 µs |
| 1,024 | 13,300 | 817 µs | 367 µs |

Pacing does not lower the frame rate: the interval is 8.333 ms with a p95 of
8.345 ms. The rate before was slightly above the cadence because the UI thread
filled the queue of drawables.

### Covered window against 0.3.0

A 400 × 300 window with one `animate-spin` element, release builds, CPU time
from `ps` over 5 s, one run each, load average 8. An opaque window of another
process covered it:

| State | 0.3.0 | After |
| --- | --- | --- |
| Visible | 5.3 % | 5.9 % |
| Covered | 156.8 % | 0.0 % |
| Visible again | 5.9 % | 6.9 % |

In 0.3.0 nothing slowed the loop of a covered window down, not even the wait for
a drawable.

### Limits

- The tree still rebuilds the display lists of the ancestors of the animated
  node. Together with the walks that remain, this grows with the number of
  mounted nodes.
- The kept picture costs width × height × 4 bytes in physical pixels, about
  15 MB in this window, and stays until a large change replaces it.
- Not measured: a 60 Hz display, input latency, Windows and Linux. The display
  link exists on macOS 14 and later only.

## Streaming image uploads 2026-12-28 (before/after)

`WgpuRenderer::ensure_image` copied the full RGBA buffer, premultiplied it,
and created a texture, view, and bind group for every new `Arc<Image>`, all on
the UI thread. An app streaming video frames as `ImageSrc::from(Arc<Image>)`
paid this per frame. Two changes address this:

- `Image::new_opaque` marks pixels the creator promises are fully opaque. The
  upload then borrows `source.data` directly instead of copying and
  premultiplying. The JPEG, WebP, and PNG decoders set the promise themselves
  when the source has no alpha channel.
- A new image takes over the texture of a dead same-size image that the
  current frame did not draw, so a stream of same-size frames rotates a small
  set of textures instead of allocating one per frame. This also bounds the
  texture memory of partial window frames, which skip cache cleanup for up to
  120 frames.

The binary `image_stream` in `bench/perf` measures this: it draws a hand-built
scene with one full-size image through `render_window_to_texture`, replacing
the image every frame. Pixel buffers are created and the GPU is drained
outside the timed section. Run with
`cargo run --release -p perf --bin image_stream -- [frames] [width] [height]`
(default 3200x2000). Three scenarios: `opaque` (new opaque image every frame),
`alpha` (new translucent image every frame), `same` (same image reused,
control). Median of 4 alternating pairs with 30 frames each, mean
microseconds per frame:

| Size | Scenario | Before | After |
| --- | --- | --- | --- |
| 3200x2000 | `opaque` | 4,865 µs | 2,420 µs |
| 3200x2000 | `alpha` | 8,697 µs | 8,759 µs |
| 3200x2000 | `same` | 34 µs | 37 µs |
| 1800x1800 | `opaque` | 2,185 µs | 1,112 µs |
| 1800x1800 | `alpha` | 3,714 µs | 3,664 µs |
| 1800x1800 | `same` | 28 µs | 30 µs |

### Reused staging memory

The remaining cost was mostly not the copy. `Queue::write_texture` allocates a
new staging buffer per call, and writing 25.6 MB into new memory causes a page
fault per page. Two further changes:

- Once an image takes over the texture of a replaced one, images of at least
  256 KiB are written into staging buffers that stay mapped and are reused.
  Images with alpha are premultiplied straight into them, without a
  full-size copy.
- The premultiply loop has no branch and uses 16-bit math, so it vectorizes.
  The results are identical for every color and alpha value.

Median of the per-run p50, 4 runs per build in alternating order, 30 frames
each, all three builds in the same session. Other builds kept the machine busy
(load average about 20 on 12 cores), so the absolute numbers are higher than in
the table above; compare the columns only within this table:

| Size | Scenario | Original | Texture reuse | Reused staging |
| --- | --- | --- | --- | --- |
| 3200x2000 | `opaque` | 7,092 µs | 3,718 µs | 1,072 µs |
| 3200x2000 | `alpha` | 13,091 µs | 13,147 µs | 2,326 µs |
| 3200x2000 | `same` | 156 µs | 148 µs | 159 µs |
| 1800x1800 | `opaque` | 3,217 µs | 2,021 µs | 571 µs |
| 1800x1800 | `alpha` | 5,840 µs | 6,205 µs | 1,101 µs |
| 1800x1800 | `same` | 107 µs | 81 µs | 67 µs |

- One copy into the staging buffer remains. Splitting it over two or four
  threads did not make it reliably faster.
- The cost is memory: a stream keeps its staging buffers (25.6 MB each at
  3200x2000, at most four) until they are unused for 120 frames or a window
  closes. A window that stops drawing keeps them until then.
- The first images of a stream still pay for new memory.
- Not measured: Windows, Linux, and discrete GPUs.

### Uploads prepared on another thread

`ImageUploader::prepare` copies the pixels on the thread that decodes the image,
so the UI thread only records the GPU copy. The scenario `prepared` calls it on
another thread, outside the timed section. Median of the p50 of 5 runs with 30
frames each, load average about 22 from other builds:

| Size | `opaque` | `prepared` | `same` |
| --- | --- | --- | --- |
| 3200x2000 | 794 µs | 232 µs | 76 µs |
| 1800x1800 | 500 µs | 197 µs | 76 µs |

The copy still happens and costs the decoding thread its time; the total work
does not shrink.
