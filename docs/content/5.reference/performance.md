---
title: "Performance measurements"
order: 9
---

# Performance measurements

This report records the measurable, reproducible performance checks for
acceptance (criteria in [testing/acceptance.md](/reference/acceptance): 120 fps when scrolling, 0 % CPU when idle, cold start under 200 ms).
The measurement app lives in `apps/perf`, the headless contract tests in
`apps/perf/tests/perf.rs`, the measurement interface (`FrameStats`,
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
(`apps/perf/tests/perf.rs`, run in `cargo test --workspace` with):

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
much work a frame really costs. The binary `pipeline` in `apps/bench-rui`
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

## Reproduction

```bash
cargo build --release -p perf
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
