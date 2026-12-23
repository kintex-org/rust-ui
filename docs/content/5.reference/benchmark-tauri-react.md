---
title: "Benchmark: rust-ui vs. Tauri 2 + React"
order: 10
---

# Benchmark: rust-ui vs. Tauri 2 + React

Comparative measurement between rust-ui and a functionally equivalent app
based on Tauri 2 + React. Two UI variants with an identical JSON output
format on stdout are measured:

- **Legacy UI** (as in the first measurement series): header plus virtualized
  10,000-row list. rust-ui side: `bench/perf`; Tauri side: the same
  view in `bench/tauri-react`. Modes: `startup`, `scroll`, `idle`.
- **Shell UI**: app shell with sidebar and four screens (list, form,
  dashboard, detail), modal dialog and animation overlay. rust-ui side:
  `bench/bench-rui`; Tauri side: `bench/tauri-react` (shell mode). Modes:
  `switch`, `mount-unmount`, `typing`, `filter`, `animation`, `memory`.
  `resize` is skipped on both sides (rationale below).

Both shell UIs are built identically in layout, sizes, and colors; the
deterministic content generators (detail text, dashboard cards,
form specification, typing text) are mirrored 1:1 and verified identical
via checksum (137 blocks, 5,008 words, checksum 77579470;
500 typing characters, 10 filter steps, 30 form controls).

The runner `bench/run.py` builds both sides in release mode, runs the modes
alternately against each other, and additionally measures from the outside
(RSS, CPU time, binary size).

## Method

### Apps and modes

| Mode | rust-ui | Tauri + React | Parameter (default) |
| --- | --- | --- | --- |
| `startup` | `bench/perf` | Legacy UI | – |
| `scroll` | `bench/perf` | Legacy UI | 240 frames |
| `idle` | `bench/perf` | Legacy UI | 5 s after 3 s settle, no frame requests |
| `switch` | `bench/bench-rui` | Shell UI | 50 rounds × 4 screens = 200 switches |
| `mount-unmount` | `bench/bench-rui` | Shell UI | 100 dialog cycles |
| `typing` | `bench/bench-rui` | Shell UI | 500 characters, one per frame |
| `filter` | `bench/bench-rui` | Shell UI | 5 rounds × 10 steps |
| `animation` | `bench/bench-rui` | Shell UI | 100 boxes, 2 s transition |
| `memory` | `bench/bench-rui` | Shell UI | 200 switches + 1000 dialog cycles |
| `resize` | – | – | skipped (see caveats) |

The shell screens: **List** (filter input + virtualized 10,000-row
list, row height 32 px, overscan 3), **Form** (30 controls: 10
text inputs, 6 checkboxes, 6 switches, 4 selects, 4 buttons; the first
input is the controlled typing target), **Dashboard** (grid of 200
cards with text, progress bar, and rounded shape), **Detail**
(5,008 words of generated text with headings). The modal dialog has
51 elements (title, description, 15 rows with two spans each, input,
two buttons), the animation overlay 100 boxes.

### "Painted" measurement

- **rust-ui**: The driver sets the state programmatically in the
  frame-stats handler; the measured time runs until the first
  frame-stats callback after that, which executes after the render
  submission of this frame. That is typically ~1 display interval
  (8.3 ms at 120 Hz).
- **Tauri + React**: The driver commits the state synchronously
  (`flushSync`) and measures until the double `requestAnimationFrame`
  after that. That is typically ~2 display intervals (33.3 ms at 60 Hz).

**Important asymmetry:** The prescribed measurement methods differ
systematically by about one display interval. All action→paint latencies
on the web side therefore carry an offset of roughly +25 ms compared to
rust-ui (2 × 16.7 ms at 60 Hz vs. 1 × 8.3 ms at 120 Hz). Within this
waiting time both sides do their work; differences in the actual work
are only visible on the web side when they exceed one frame interval.
The tables should therefore not be read as "rust-ui is factor 4
faster". **The action→paint latencies of the four views
(`switch`, `mount-unmount`, `typing`, `filter`) are explicitly not
directly comparable between the sides; no arithmetic subtraction of the
offset is performed.** Whether a shared external measurement point could
be added is examined in the following section.

### External observation of visible frames (feasibility check)

Checked on 2026-12-18 whether a shared measurement point via identical
external observation of visible frames on both sides can be added
robustly. Result: technically feasible, but not robustly validated for
the benchmark — therefore the different measurement boundaries remain in
place.

Measured findings on this machine (macOS 27.3, load 8–16 during the
tests):

- `screencapture` CLI: 1.1–3.4 s per capture (5 measurements, full
  screen 3024×1964) — unusable as a frame observer.
- `CGWindowListCreateImage`: no longer available on macOS 27.3
  (compile error "Please use ScreenCaptureKit instead").
- ScreenCaptureKit (display capture): runs without a permission dialog,
  ~60 fps (182 frames in 3 s, mean interval 17.3 ms).
- ScreenCaptureKit (window capture, dedicated 800×600 probe window):
  20 of 20 color changes detected; latency action → first captured frame
  with the new color: mean 10.5 ms, min 2.2 ms, max 14.8 ms. The pts of
  the sample buffers run in the mach absolute clock, the same clock the
  runner uses for its stdout timestamps — a shared time base would
  therefore exist.
- Window capture of the real benchmark windows: both
  `rust-ui perf - scroll` and `tauri-react perf - idle` are found
  (onScreen) and the stream starts without a permission dialog.
- Observer effect (3 alternating pairs `perf scroll 240`): interval mean
  without capture 8.408–8.457 ms, with capture running 8.420–8.492 ms —
  no significant interference with the mean; the p95 tails scatter under
  the fluctuating load on both sides (8.6–8.7 ms without, 9.1–17.1 ms
  with capture) and are thus not quantifiable.

Why it was nevertheless not adopted as a measurement point: for a robust
benchmark mode, the following would still need validation — (1) change
detection on real screen content (thresholds, partial repaints instead
of full-screen changes), (2) jitter of the trigger correlation via
stdout markers under load, (3) frame-drop/coalescing behavior of
SCStream with 50 rapid changes in a row, (4) the observer effect on the
tails under sustained load, (5) reproducibility on machines where
ScreenCaptureKit requires an interactive TCC grant. Without this
validation, an external mode would produce exactly the misleading
numbers that the fairness rules exclude. The check itself is thus
documented; an integration would be a separate, larger step.

### Further measurement definitions

- **Statistics**: mean, p50, p95, p99, max over the samples; percentiles
  nearest-rank, implemented identically on both sides.
- **idle**: Both sides request no frames in the 5 s window (after 3 s
  settle); the window is awaited with a single timer (rust-ui:
  `schedule_at`, web: `setTimeout`). Frame and wakeup counters are
  reported (web: actually fired rAF callbacks, 0 without a request); the
  CPU time in the window is recorded by the runner externally from `ps`
  across all associated processes.
- **switch**: per switch, time from the screen change until the painted
  new screen; reported per target screen and overall.
- **mount-unmount**: opening and closing of the dialog, each measured
  time until painted.
- **typing**: 500 characters into the controlled input, one per frame.
  Trusted key events cannot be injected programmatically on either side
  (rust-ui exposes no event injection in windowed mode; browsers do not
  allow trusted key events from JS). Both sides therefore drive the
  controlled value directly (rust-ui: value signal; web: state update)
  and measure state update → painted frame.
- **filter**: the ten growing prefixes of `row 123456`; match =
  case-insensitive substring of `Row {i}` on both sides.
- **animation**: rust-ui uses the pipeline transitions
  (`transition-[opacity,transform] duration-2000`), the web side CSS
  transitions (`opacity 2s, transform 2s`). Refresh interval = p25 of
  the collected intervals; dropped = intervals above 1.5 × refresh.
- **memory**: marker lines on stdout after startup (3 s settle), after
  200 screen switches, and after 1000 dialog cycles; the runner
  timestamps each stdout line and assigns the externally sampled RSS
  (median of the samples in the second before the marker).
- **External measurements**: RSS sum over all associated processes
  (sampler: 50 ms burst at the beginning, then 250 ms; peak = maximum,
  can underestimate the true peak), CPU time from `ps` (10 ms
  resolution, monotone envelope per PID), binary size. WKWebView
  processes (WebContent/GPU/Networking) hang under launchd on macOS
  (PPID 1) and are assigned via the name: every `com.apple.WebKit.*`
  process that appears after start and was not in the pre-launch
  snapshot counts toward the Tauri sum.
- **Runs**: alternating between the apps (even repetition rust-ui
  first), defaults 10× startup, 3× scroll/idle/switch/mount-unmount/
  typing/filter/animation, 1× memory.

## Measurement environment

- MacBook Pro (Mac18,1), Apple M6, 32 GB RAM, macOS 27.3 (Build 26C60),
  Liquid Retina XDR Display (ProMotion, 120 Hz)
- Main run 2026-12-18 02:32: `uptime` at start:
  `2:32  up 3 days, 17:40, 1 user, load averages: 4.79 8.04 10.90`
- Memory follow-up run 02:44: `load averages: 5.57 11.39 12.26`
- Idle follow-up run 02:52 (both sides with no frame requests):
  `load averages: 9.68 10.65 11.54`
- Versions: rustc 1.100.1, node v26.13.1, npm 11.20.0, python3 3.9.6,
  react/react-dom 19.3.1, @tauri-apps/api 2.13.0, tauri (crate) 2.13.1,
  vite 8.4.4

## Results

All numbers from real runs of the runner (exit 0, no failed runs).
Legacy modes from the main run 02:32, shell modes likewise, the memory
mode from the follow-up run 02:44 and the idle mode from the follow-up
run 02:52 (rationales in the caveats).

### Binary sizes (release)

| Binary | Size (MiB) |
| --- | --- |
| perf (legacy UI) | 18.57 |
| bench-rui (shell UI) | 19.62 |
| tauri-react (both UIs) | 9.75 |

### Mode `startup`, 10 runs per app (legacy UI)

| Metric | rust-ui median | rust-ui min | rust-ui max | tauri-react median | tauri-react min | tauri-react max |
| --- | --- | --- | --- | --- | --- | --- |
| startup_ms | 107.135 | 95.100 | 130.877 | 321.163 | 303.591 | 402.536 |
| first_frame_work_ms | 11.343 | 10.395 | 13.471 | 82.000 | 78.000 | 88.000 |
| Peak RSS (MiB) | 87.828 | 87.516 | 93.188 | 161.500 | 160.391 | 170.547 |
| Total CPU time (ms) | 100.000 | 100.000 | 130.000 | 260.000 | 250.000 | 300.000 |

### Mode `scroll`, 240 frames, 3 runs per app (legacy UI)

| Metric | rust-ui median | rust-ui min | rust-ui max | tauri-react median | tauri-react min | tauri-react max |
| --- | --- | --- | --- | --- | --- | --- |
| interval mean (ms) | 8.443 | 8.442 | 8.505 | 16.669 | 16.665 | 16.669 |
| interval p95 (ms) | 9.057 | 9.040 | 9.496 | 18.000 | 18.000 | 18.000 |
| interval p99 (ms) | 12.530 | 10.934 | 13.120 | 18.000 | 18.000 | 18.000 |
| interval max (ms) | 45.487 | 44.755 | 57.676 | 18.000 | 18.000 | 18.000 |
| work mean (ms) | 8.223 | 8.170 | 8.231 | 0.347 | 0.305 | 0.347 |
| work p95 (ms) | 8.839 | 8.546 | 9.198 | 1.000 | 1.000 | 1.000 |
| work p99 (ms) | 9.708 | 9.451 | 10.883 | 1.000 | 1.000 | 1.000 |
| work max (ms) | 18.166 | 14.525 | 18.208 | 1.000 | 1.000 | 1.000 |
| wakeups | 240.000 | 240.000 | 240.000 | 242.000 | 242.000 | 242.000 |
| Peak RSS (MiB) | 106.906 | 106.641 | 106.953 | 205.891 | 204.984 | 207.391 |
| Total CPU time (ms) | 400.000 | 380.000 | 430.000 | 890.000 | 860.000 | 920.000 |

### Mode `idle`, 5 s window after 3 s settle, no frame requests, 3 runs per app (legacy UI, follow-up run 02:52)

| Metric | rust-ui median | rust-ui min | rust-ui max | tauri-react median | tauri-react min | tauri-react max |
| --- | --- | --- | --- | --- | --- | --- |
| frames_during_idle | 0.000 | 0.000 | 0.000 | 0.000 | 0.000 | 0.000 |
| frames_total | 3.000 | 3.000 | 3.000 | 2.000 | 2.000 | 2.000 |
| wakeups_total | 4.000 | 4.000 | 4.000 | 4.000 | 4.000 | 4.000 |
| CPU time in the idle window (ms) | 0.000 | 0.000 | 20.000 | 20.000 | 0.000 | 50.000 |
| Peak RSS (MiB) | 96.766 | 96.625 | 97.125 | 176.391 | 175.547 | 176.531 |
| Total CPU time (ms) | 160.000 | 160.000 | 210.000 | 380.000 | 340.000 | 400.000 |

### Mode `switch`, 50 rounds (200 switches), 3 runs per app (shell UI)

| Metric | rust-ui median | rust-ui min | rust-ui max | tauri-react median | tauri-react min | tauri-react max |
| --- | --- | --- | --- | --- | --- | --- |
| overall mean (ms) | 8.495 | 8.420 | 8.523 | 33.335 | 33.325 | 33.335 |
| overall p50 (ms) | 8.278 | 8.204 | 8.311 | 33.000 | 33.000 | 33.000 |
| overall p95 (ms) | 10.776 | 9.368 | 10.956 | 34.000 | 34.000 | 34.000 |
| overall p99 (ms) | 17.984 | 12.431 | 18.384 | 34.000 | 34.000 | 35.000 |
| overall max (ms) | 38.627 | 31.580 | 38.748 | 35.000 | 34.000 | 36.000 |
| list mean (ms) | 7.752 | 7.553 | 8.084 | 33.280 | 33.220 | 33.320 |
| list p95 (ms) | 8.745 | 8.506 | 9.252 | 34.000 | 34.000 | 34.000 |
| form mean (ms) | 8.177 | 8.152 | 8.456 | 33.380 | 33.360 | 33.460 |
| form p95 (ms) | 8.681 | 8.591 | 9.436 | 34.000 | 34.000 | 34.000 |
| dashboard mean (ms) | 10.622 | 8.338 | 10.800 | 33.280 | 33.140 | 33.360 |
| dashboard p95 (ms) | 14.111 | 9.051 | 14.223 | 34.000 | 34.000 | 34.000 |
| detail mean (ms) | 7.585 | 7.428 | 8.803 | 33.400 | 33.260 | 33.520 |
| detail p95 (ms) | 7.937 | 7.507 | 9.782 | 34.000 | 34.000 | 34.000 |
| Peak RSS (MiB) | 149.484 | 148.875 | 156.438 | 237.844 | 233.984 | 243.391 |

### Mode `mount-unmount`, 100 cycles, 3 runs per app (shell UI)

| Metric | rust-ui median | rust-ui min | rust-ui max | tauri-react median | tauri-react min | tauri-react max |
| --- | --- | --- | --- | --- | --- | --- |
| open mean (ms) | 8.350 | 8.346 | 8.552 | 33.290 | 33.270 | 33.310 |
| open p50 (ms) | 8.330 | 8.319 | 8.344 | 33.000 | 33.000 | 33.000 |
| open p95 (ms) | 8.625 | 8.519 | 9.577 | 34.000 | 34.000 | 34.000 |
| open p99 (ms) | 10.221 | 10.082 | 10.449 | 34.000 | 34.000 | 35.000 |
| open max (ms) | 11.041 | 10.522 | 26.030 | 35.000 | 35.000 | 37.000 |
| close mean (ms) | 8.360 | 8.185 | 8.533 | 33.380 | 33.360 | 33.380 |
| close p50 (ms) | 8.286 | 8.257 | 8.294 | 33.000 | 33.000 | 33.000 |
| close p95 (ms) | 8.462 | 8.387 | 8.992 | 34.000 | 34.000 | 35.000 |
| close p99 (ms) | 10.353 | 8.465 | 10.363 | 34.000 | 34.000 | 35.000 |
| close max (ms) | 14.760 | 8.489 | 30.481 | 34.000 | 34.000 | 35.000 |
| Peak RSS (MiB) | 101.500 | 101.500 | 101.703 | 200.531 | 199.828 | 206.688 |

### Mode `typing`, 500 characters, 3 runs per app (shell UI)

| Metric | rust-ui median | rust-ui min | rust-ui max | tauri-react median | tauri-react min | tauri-react max |
| --- | --- | --- | --- | --- | --- | --- |
| latency mean (ms) | 8.263 | 8.261 | 8.280 | 33.332 | 33.324 | 33.334 |
| latency p50 (ms) | 8.251 | 8.248 | 8.261 | 33.000 | 33.000 | 33.000 |
| latency p95 (ms) | 9.124 | 8.858 | 9.290 | 34.000 | 34.000 | 34.000 |
| latency p99 (ms) | 9.769 | 9.688 | 10.161 | 34.000 | 34.000 | 35.000 |
| latency max (ms) | 21.893 | 15.981 | 26.538 | 35.000 | 35.000 | 35.000 |
| Peak RSS (MiB) | 116.719 | 116.531 | 120.250 | 221.734 | 220.625 | 225.562 |

### Mode `filter`, 5 rounds × 10 steps, 3 runs per app (shell UI)

| Metric | rust-ui median | rust-ui min | rust-ui max | tauri-react median | tauri-react min | tauri-react max |
| --- | --- | --- | --- | --- | --- | --- |
| overall mean (ms) | 8.092 | 7.972 | 8.261 | 33.320 | 33.320 | 33.400 |
| overall p50 (ms) | 7.911 | 7.884 | 7.916 | 33.000 | 33.000 | 33.000 |
| overall p95 (ms) | 8.599 | 8.336 | 9.097 | 34.000 | 34.000 | 34.000 |
| overall p99 (ms) | 20.924 | 17.604 | 22.077 | 35.000 | 34.000 | 35.000 |
| overall max (ms) | 20.924 | 17.604 | 22.077 | 35.000 | 34.000 | 35.000 |
| step 1 mean (ms) | 7.932 | 7.120 | 8.076 | 33.400 | 33.000 | 33.600 |
| step 2 mean (ms) | 7.940 | 7.819 | 7.970 | 33.400 | 33.000 | 33.400 |
| step 3 mean (ms) | 7.867 | 7.840 | 7.884 | 33.400 | 33.200 | 33.400 |
| step 4 mean (ms) | 7.978 | 7.924 | 7.997 | 33.600 | 33.000 | 33.600 |
| step 5 mean (ms) | 7.822 | 7.795 | 7.882 | 33.400 | 32.800 | 33.800 |
| step 6 mean (ms) | 7.864 | 7.811 | 8.248 | 33.200 | 33.000 | 33.600 |
| step 7 mean (ms) | 7.918 | 7.841 | 10.331 | 33.200 | 33.000 | 33.400 |
| step 8 mean (ms) | 8.708 | 8.017 | 10.443 | 33.600 | 33.200 | 33.600 |
| step 9 mean (ms) | 7.721 | 7.000 | 9.764 | 33.200 | 33.000 | 33.600 |
| step 10 mean (ms) | 7.969 | 7.607 | 8.165 | 33.600 | 33.400 | 33.800 |
| Peak RSS (MiB) | 102.359 | 102.016 | 102.609 | 199.828 | 199.391 | 199.828 |

### Mode `animation`, 100 boxes, 2 s, 3 runs per app (shell UI)

| Metric | rust-ui median | rust-ui min | rust-ui max | tauri-react median | tauri-react min | tauri-react max |
| --- | --- | --- | --- | --- | --- | --- |
| refresh (ms) | 8.139 | 8.127 | 8.142 | 16.000 | 16.000 | 16.000 |
| frames | 237.000 | 236.000 | 237.000 | 119.000 | 119.000 | 119.000 |
| dropped_frames | 3.000 | 3.000 | 3.000 | 0.000 | 0.000 | 0.000 |
| duration (ms) | 1997.321 | 1996.394 | 1998.871 | 2002.000 | 2000.000 | 2002.000 |
| interval mean (ms) | 8.436 | 8.431 | 8.464 | 16.655 | 16.647 | 16.655 |
| interval p50 (ms) | 8.315 | 8.299 | 8.332 | 17.000 | 17.000 | 17.000 |
| interval p95 (ms) | 9.566 | 9.009 | 9.711 | 18.000 | 18.000 | 18.000 |
| interval p99 (ms) | 15.591 | 12.442 | 16.213 | 18.000 | 18.000 | 18.000 |
| interval max (ms) | 20.528 | 19.117 | 23.645 | 18.000 | 18.000 | 18.000 |
| Peak RSS (MiB) | 199.875 | 197.453 | 200.016 | 212.734 | 211.578 | 213.812 |

### Mode `memory`, 200 switches + 1000 dialog cycles, 1 run per app (shell UI, follow-up run 02:44)

| Metric | rust-ui median | rust-ui min | rust-ui max | tauri-react median | tauri-react min | tauri-react max |
| --- | --- | --- | --- | --- | --- | --- |
| switch mean (ms) | 8.344 | 8.344 | 8.344 | 33.240 | 33.240 | 33.240 |
| switch p95 (ms) | 9.224 | 9.224 | 9.224 | 34.000 | 34.000 | 34.000 |
| dialog open mean (ms) | 8.020 | 8.020 | 8.020 | 33.334 | 33.334 | 33.334 |
| dialog open p95 (ms) | 8.438 | 8.438 | 8.438 | 34.000 | 34.000 | 34.000 |
| dialog close mean (ms) | 8.612 | 8.612 | 8.612 | 33.332 | 33.332 | 33.332 |
| dialog close p95 (ms) | 9.019 | 9.019 | 9.019 | 34.000 | 34.000 | 34.000 |
| RSS after startup (MiB) | 98.953 | 98.953 | 98.953 | 176.484 | 176.484 | 176.484 |
| RSS after screen switches (MiB) | 147.938 | 147.938 | 147.938 | 288.547 | 288.547 | 288.547 |
| RSS after dialog cycles (MiB) | 127.781 | 127.781 | 127.781 | 217.375 | 217.375 | 217.375 |
| Peak RSS (MiB) | 150.516 | 150.516 | 150.516 | 297.391 | 297.391 | 297.391 |

Marker lines of the memory follow-up run (raw output):

```
rust-ui:    {"after_startup": 98.953125, "after_switches": 147.9375, "after_dialogs": 127.78125}
tauri-react: {"after_startup": 176.484375, "after_switches": 288.546875, "after_dialogs": 217.375}
```

### Mode `resize`

Skipped on both sides: the rust-ui platform offers no programmatically
controlled window resize (only interactive drag resize), therefore there
is no equivalent measurement on both sides.

## Interpretation

- **Measurement methodology dominates the action latencies.** As
  explained under "Method", the web side measures with double rAF
  (~2 intervals at 60 Hz ≈ 33 ms), rust-ui until the first frame after
  that (~1 interval at 120 Hz ≈ 8.3 ms). The web values in `switch`,
  `mount-unmount`, `typing`, `filter`, and `memory` are therefore almost
  constant around 33 ms — the waiting time for the frames dominates,
  the actual work fits within it. rust-ui differentiates by work
  instead: on screen switch, the dashboard mount costs 10.6 ms on
  average (p95 14.1 ms) vs. 7.6–8.2 ms for the other screens; the
  detail screen shows p99/max around 31–39 ms because the first mounts
  pay for the text shaping of the 5,008 words (after that the cache
  kicks in).
- **Startup:** rust-ui is roughly 3× faster (median 107 ms vs. 321 ms)
  and stays under the 200 ms budget; Tauri is above it. The first frame
  costs ≈ 82 ms on the web side (React mount + first paint) vs.
  ≈ 11 ms; the rest is WebView initialization plus loading and
  evaluating the JS bundle. The values reproduce the first measurement
  series (back then 106/325 ms median).
- **Scrolling (legacy):** rust-ui holds the 120 Hz cadence (interval
  mean 8.44 ms, individual hiccups up to 45–58 ms as known from
  `/reference/performance`); WKWebView clocks rAF at 60 Hz (16.67 ms, very
  uniform, max 18 ms). The `work` values are not comparable (rust-ui
  including present backpressure, web only JS+layout in the rAF
  callback).
- **Animation:** Both sides hold their cadence: rust-ui renders the
  transition at 120 Hz (237 frames in 2 s, 3 dropped frames under
  load), WKWebView at 60 Hz (119 frames, 0 dropped, max 18 ms).
- **Idle:** With no permanent frame requests, both sides render 0 frames
  in the 5 s window with 4 wakeups each (follow-up run 02:52). The CPU
  time in the window recorded externally from `ps` is at median 0 ms
  for rust-ui (max 20 ms) and 20 ms for Tauri (max 50 ms) — within the
  10 ms resolution of `ps` practically tied; the values are quantized
  to the raster (0/20/50 ms), outliers are in the min/max columns. The
  total CPU time is dominated by startup (160 vs. 380 ms). The
  different display cadences (120 Hz ProMotion vs. 60 Hz WKWebView)
  play no role here because neither side requests frames; they only
  show in `scroll` and `animation`.
- **Memory over time:** Both sides grow significantly during the 200
  screen switches (rust-ui +49 MiB, Tauri +112 MiB) — this is
  predominantly cache warming (text shaping, raster, WebKit-internal
  caches), not proof of leaks. The 1000 dialog cycles show no monotonic
  growth within the measurement accuracy; the marker after the dialogs
  fluctuates considerably across runs (rust-ui 128–154 MiB, Tauri
  217–306 MiB across the valid runs) because the marker is a 1-second
  median during ongoing allocation churn. A single run is not enough to
  separate cache effects from leaks.
- **Memory in general:** rust-ui is in all modes at about half the RSS
  of the Tauri side (e.g. scroll 107 vs. 206 MiB, switch 149 vs.
  238 MiB). The Tauri sum includes the separate WebKit XPC processes.
- **Where Tauri does better or equal:** smaller binary (9.75 MiB vs.
  18.57/19.62 MiB — though against Rust binaries that statically link
  renderer and platform, while WebKit is a shared system component and
  appears in no number); very uniform frame pacing without outliers
  (scroll max 18 ms, animation 0 dropped frames); tied when idle with
  no frame requests at 0–50 ms CPU in the 5 s window (10 ms
  rasterization); the JavaScript work per frame is small (scroll work
  mean 0.35 ms).

## Limits and caveats

- **Machine load:** The main run started at load 4.8/8.0/10.9, the
  memory follow-up run at 5.6/11.4/12.3, the idle follow-up run at
  9.7/10.7/11.5 (12 cores, other processes on the machine). An earlier
  complete run at load 21.7 was discarded due to outliers; the values
  scatter visibly with the load.
- **Discarded measurement attempts:** One memory attempt was
  invalidated by an environment stall (one dialog close measured 147 s;
  no WebContent crash according to DiagnosticReports), another by an
  occluded window (unthrottled redraws, sub-frame latencies). All
  reported numbers come from runs with a visible, vsync-coupled window
  (rust-ui latencies ≈ 8.3 ms prove the cadence).
- **Measurement offset double rAF:** see Method — the web latencies
  carry systematically ≈ +25 ms compared to rust-ui; the action
  latencies of the four views are therefore not directly comparable, no
  arithmetic offset subtraction is performed. An external observation
  of visible frames as a shared measurement point was checked (see
  Method), but not adopted as robustly validated.
- **1 ms rasterization:** `performance.now()` is rasterized to 1 ms in
  WKWebView; the web percentiles (p95 = p99 = 34/35 ms) partly show
  this rasterization.
- **Idle measurement limits:** The web side cannot observe
  WebView-internal frames without an rAF request from JS;
  `frames_during_idle` is there the number of actually fired rAF
  callbacks (0 without a request by construction). The CPU time in the
  window comes externally from `ps` (10 ms resolution) and is therefore
  quantized to 0/10/20/50 ms. Different cadences (120 Hz ProMotion vs.
  60 Hz WKWebView) only affect modes with frame requests (`scroll`,
  `animation`, action latencies), not the idle mode.
- **work values not comparable** (present backpressure vs. JS+layout,
  see Interpretation).
- **typing:** No trusted key events on either side; both drive the
  controlled value programmatically (see Method).
- **resize skipped:** no programmatically controlled window size in
  rui-platform; omitted for both sides as specified.
- **Memory markers are noisy:** 1 run, 1-second median before the
  marker; the after-dialog values fluctuate across runs (see
  Interpretation). The statement "no monotonic growth with dialog
  churn" is to be read within this accuracy.
- **WebKit assignment via name matching:** A foreign
  `com.apple.WebKit.*` process during a measurement window would be
  counted; this was not observed.
- **Sampler's own load:** one `ps` every 250 ms (≈ 20 ms CPU per call),
  hits both sides symmetrically. RSS peak from samples can underestimate
  the true peak; CPU times have 10 ms resolution.
- **Only macOS/WKWebView measured** — not representative for WebView2
  (Windows) or WebKitGTK (Linux). WKWebView did not adopt the 120 Hz
  ProMotion cadence here (rAF ran at 60 Hz).
- **Control details approximated:** checkbox/switch/select are
  handwritten CSS on the web side and primitives with explicit classes
  on the rust-ui side; outer sizes and colors are equal, the internals
  (e.g. thumb position in the switch) are simplified and static on both
  sides.
- **Font rendering** differs (WebKit vs. Parley) — same texts, sizes,
  and colors, not pixel-identical glyphs.
- The Tauri mode is injected via initialization script
  (`window.__BENCH_CONFIG__`) synchronously before the first render, so
  that the legacy startup measurement contains no additional roundtrip
  and two UIs are never mounted.

## Reproduction

```bash
# Everything: build + measure (defaults see mode table)
python3 bench/run.py

# Only measure (binaries present), individual modes:
python3 bench/run.py --skip-build --only memory
python3 bench/run.py --skip-build --only switch,typing

# Individual modes directly (shell modes read parameters from arg2/environment):
./target/release/perf startup
./target/release/perf scroll 240
./target/release/perf idle 5
./target/release/bench-rui switch 50
PERF_CYCLES=100 ./target/release/bench-rui mount-unmount
./target/release/bench-rui typing
./target/release/bench-rui filter 5
./target/release/bench-rui animation 2
PERF_DIALOGS=1000 ./target/release/bench-rui memory 200
./bench/tauri-react/src-tauri/target/release/tauri-react-perf startup
PERF_ROUNDS=50 ./bench/tauri-react/src-tauri/target/release/tauri-react-perf switch
# ... analogously for the other modes (same env variables)
```

Notes for this machine: `NODE_ENV=production` is set in the shell, which
is why the runner calls `npm ci --include=dev`. The Tauri build needs
`src-tauri/icons/icon.png` (tauri-codegen requires it even with bundling
disabled); a minimal PNG is included. The headless contract tests of the
shell run with `RUI_REQUIRE_GPU=1 cargo test -p bench-rui` (6 tests:
shell/screens, filter, dialog, overlay, generators).
