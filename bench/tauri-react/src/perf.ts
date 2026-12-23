import { invoke } from '@tauri-apps/api/core'
import { callbacks, controller } from './controller'
import type { LaunchConfig } from './config'
import { ROW_COUNT } from './rows'
import { fixed3, summarize } from './stats'

// Same settle phase as bench/perf: window-server lifecycle events during the
// first seconds after a window opens must not pollute the idle window.
const SETTLE_SECONDS = 3

/**
 * Runs a legacy measurement mode (startup, scroll, idle) handed over from
 * main.tsx after the double rAF. Every mode ends by handing one JSON line to
 * Rust (`print_result` / `report_startup`), which prints it on stdout and
 * exits.
 */
export async function runMode(config: LaunchConfig, mountStart: number): Promise<void> {
  switch (config.mode) {
    case 'startup':
      return runStartup(mountStart)
    case 'scroll':
      return runScroll(config.frames)
    case 'idle':
      return runIdle(config.seconds)
    default:
      return fail(`unknown mode "${config.mode}"; expected scroll, idle, or startup`)
  }
}

async function fail(message: string): Promise<void> {
  await invoke('print_result', { line: `{"error":${JSON.stringify(message)}}` })
}

function runStartup(mountStart: number): Promise<void> {
  // The double rAF in main.tsx has fired, so the mounted UI has painted once.
  const firstFrameWorkMs = performance.now() - mountStart
  return invoke('report_startup', { firstFrameWorkMs })
}

async function runScroll(targetFrames: number): Promise<void> {
  if (targetFrames < 2) {
    return fail('scroll mode needs at least 2 frames (the first is warmup)')
  }
  const intervals: number[] = []
  const works: number[] = []
  let previousTs: number | null = null
  let frame = 0
  await new Promise<void>((resolve) => {
    const step = (ts: number) => {
      callbacks.raf += 1
      frame += 1
      if (previousTs !== null) intervals.push(ts - previousTs)
      previousTs = ts
      const workStart = performance.now()
      // One row per frame, aligned to the top like ScrollAlign::Start.
      controller.current?.scrollToRow(frame)
      controller.current?.forceLayout()
      // The first frame is warmup and excluded, like bench/perf.
      if (frame > 1) works.push(performance.now() - workStart)
      if (frame < targetFrames) requestAnimationFrame(step)
      else resolve()
    }
    requestAnimationFrame(step)
  })
  const interval = summarize(intervals)
  const work = summarize(works)
  const line =
    `{"mode":"scroll","rows":${ROW_COUNT},"frames":${intervals.length},"warmup_frames":1,` +
    `"interval_ms":{"mean":${fixed3(interval.mean)},"p95":${fixed3(interval.p95)},"p99":${fixed3(interval.p99)},"max":${fixed3(interval.max)}},` +
    `"work_ms":{"mean":${fixed3(work.mean)},"p95":${fixed3(work.p95)},"p99":${fixed3(work.p99)},"max":${fixed3(work.max)}},` +
    `"wakeups":${callbacks.raf}}`
  await invoke('print_result', { line })
}

async function runIdle(seconds: number): Promise<void> {
  // Clamp like bench/perf (.max(1)).
  const windowSeconds = Math.max(1, seconds)
  await new Promise((resolve) => {
    callbacks.timers += 1
    setTimeout(resolve, SETTLE_SECONDS * 1000)
  })
  // Like bench/perf, no frame is requested during the idle window: it is
  // waited out with a single timer. rAF callbacks that still fire during
  // the window are counted (without a request there are none); WebView-
  // internal frames are not observable from JS without requesting them.
  // CPU time during the window is captured externally by the runner.
  const rafAtWindowStart = callbacks.raf
  await new Promise((resolve) => {
    callbacks.timers += 1
    setTimeout(resolve, windowSeconds * 1000)
  })
  const duringIdle = callbacks.raf - rafAtWindowStart
  const line =
    `{"mode":"idle","seconds":${windowSeconds},"settle_seconds":${SETTLE_SECONDS},` +
    `"frames_total":${callbacks.raf},"frames_during_idle":${duringIdle},` +
    `"wakeups_total":${callbacks.raf + callbacks.timers}}`
  await invoke('print_result', { line })
}
