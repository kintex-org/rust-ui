import { invoke } from '@tauri-apps/api/core'
import type { LaunchConfig } from './config'
import {
  ANIM_BOX_COUNT,
  DIALOG_ROWS,
  FILTER_QUERY,
  filterSteps,
  typingText,
} from './generators'
import { SCREENS, shellController, type Screen } from './shellController'
import { summarize, statsJson } from './stats'

// Drivers for the shell modes. Every action is triggered programmatically
// and in-process; "painted" is measured as double requestAnimationFrame
// after the synchronous state update, mirroring the rust-ui side's first
// frame-stats callback after the change (which includes roughly one display
// interval less; see docs/content/5.reference/benchmark-tauri-react.md).

function now(): number {
  return performance.now()
}

function doubleRaf(): Promise<void> {
  return new Promise((resolve) => {
    requestAnimationFrame(() => requestAnimationFrame(() => resolve()))
  })
}

function controller() {
  const ctrl = shellController.current
  if (!ctrl) throw new Error('shell controller is not mounted')
  return ctrl
}

/** Two warmup frames so the initial mount does not pollute the samples. */
async function warmup(): Promise<void> {
  await doubleRaf()
  await doubleRaf()
}

export async function runShellMode(config: LaunchConfig): Promise<void> {
  switch (config.mode) {
    case 'switch':
      return runSwitch(config.rounds)
    case 'mount-unmount':
      return runMountUnmount(config.cycles)
    case 'typing':
      return runTyping()
    case 'filter':
      return runFilter(config.rounds)
    case 'animation':
      return runAnimation(config.seconds)
    case 'memory':
      return runMemory(config.switches, config.dialogs)
    default:
      return fail(`unknown mode "${config.mode}"`)
  }
}

async function fail(message: string): Promise<void> {
  await invoke('print_result', { line: `{"error":${JSON.stringify(message)}}` })
}

async function runSwitch(rounds: number): Promise<void> {
  const ctrl = controller()
  await warmup()
  const overall: number[] = []
  const perScreen: Record<Screen, number[]> = {
    list: [],
    form: [],
    dashboard: [],
    detail: [],
  }
  const total = rounds * SCREENS.length
  let nextIndex = 1
  for (let done = 0; done < total; done++) {
    const target = SCREENS[nextIndex % SCREENS.length]
    nextIndex += 1
    const start = now()
    ctrl.setScreen(target)
    await doubleRaf()
    const latency = now() - start
    overall.push(latency)
    perScreen[target].push(latency)
  }
  const perScreenJson = SCREENS.map(
    (screen) => `"${screen}":${statsJson(summarize(perScreen[screen]))}`,
  ).join(',')
  const line =
    `{"mode":"switch","rounds":${rounds},"switches":${total},` +
    `"overall_ms":${statsJson(summarize(overall))},"per_screen_ms":{${perScreenJson}}}`
  await invoke('print_result', { line })
}

async function runMountUnmount(cycles: number): Promise<void> {
  const ctrl = controller()
  await warmup()
  const openSamples: number[] = []
  const closeSamples: number[] = []
  for (let done = 0; done < cycles; done++) {
    let start = now()
    ctrl.setDialogOpen(true)
    await doubleRaf()
    openSamples.push(now() - start)
    start = now()
    ctrl.setDialogOpen(false)
    await doubleRaf()
    closeSamples.push(now() - start)
  }
  const elements = 2 + DIALOG_ROWS * 3 + 4
  const line =
    `{"mode":"mount-unmount","cycles":${cycles},"elements":${elements},` +
    `"open_ms":${statsJson(summarize(openSamples))},` +
    `"close_ms":${statsJson(summarize(closeSamples))}}`
  await invoke('print_result', { line })
}

async function runTyping(): Promise<void> {
  const ctrl = controller()
  ctrl.setScreen('form')
  await warmup()
  const chars = [...typingText()]
  const samples: number[] = []
  let value = ''
  for (const ch of chars) {
    value += ch
    const start = now()
    ctrl.setTypeValue(value)
    await doubleRaf()
    samples.push(now() - start)
  }
  const line = `{"mode":"typing","chars":${chars.length},"latency_ms":${statsJson(summarize(samples))}}`
  await invoke('print_result', { line })
}

async function runFilter(rounds: number): Promise<void> {
  const ctrl = controller()
  ctrl.setScreen('list')
  await warmup()
  const steps = filterSteps()
  const overall: number[] = []
  const perStep: number[][] = steps.map(() => [])
  for (let round = 0; round < rounds; round++) {
    if (round > 0) {
      // Reset to the unfiltered list; untimed, like the rust-ui side.
      ctrl.setQuery('')
      await doubleRaf()
    }
    for (let step = 0; step < steps.length; step++) {
      const start = now()
      ctrl.setQuery(steps[step])
      await doubleRaf()
      const latency = now() - start
      overall.push(latency)
      perStep[step].push(latency)
    }
  }
  const perStepJson = perStep
    .map((samples, index) => `"${index + 1}":${statsJson(summarize(samples))}`)
    .join(',')
  const line =
    `{"mode":"filter","rounds":${rounds},"steps":${steps.length},"query":"${FILTER_QUERY}",` +
    `"overall_ms":${statsJson(summarize(overall))},"per_step_ms":{${perStepJson}}}`
  await invoke('print_result', { line })
}

async function runAnimation(seconds: number): Promise<void> {
  const ctrl = controller()
  ctrl.setScreen('dashboard')
  await warmup()
  ctrl.setAnimOverlay(true)
  await doubleRaf()
  const intervals: number[] = []
  const start = now()
  ctrl.setAnimOn(true)
  await new Promise<void>((resolve) => {
    const end = start + seconds * 1000
    let last: number | null = null
    const tick = (ts: number) => {
      if (last !== null) intervals.push(ts - last)
      last = ts
      if (now() < end) requestAnimationFrame(tick)
      else resolve()
    }
    requestAnimationFrame(tick)
  })
  const duration = now() - start
  ctrl.setAnimOn(false)
  ctrl.setAnimOverlay(false)
  const sorted = [...intervals].sort((a, b) => a - b)
  // Refresh interval estimated as the p25 of the collected intervals, like
  // the rust-ui side (index len/4 over the sorted samples).
  const refresh =
    sorted.length === 0
      ? 0
      : sorted[Math.min(Math.floor(sorted.length / 4), sorted.length - 1)]
  const dropped = intervals.filter((interval) => interval > 1.5 * refresh).length
  const line =
    `{"mode":"animation","elements":${ANIM_BOX_COUNT},"seconds":${seconds},` +
    `"duration_ms":${duration.toFixed(3)},"refresh_ms":${refresh.toFixed(3)},` +
    `"frames":${intervals.length},"dropped_frames":${dropped},` +
    `"interval_ms":${statsJson(summarize(intervals))}}`
  await invoke('print_result', { line })
}

async function mark(name: string): Promise<void> {
  await invoke('print_marker', { line: `{"mode":"memory","mark":"${name}"}` })
}

async function runMemory(switches: number, dialogs: number): Promise<void> {
  const ctrl = controller()
  // Same 3 s settle phase as the rust-ui side and the legacy idle mode.
  await new Promise((resolve) => setTimeout(resolve, 3000))
  await mark('after_startup')

  const switchSamples: number[] = []
  let nextIndex = 1
  for (let done = 0; done < switches; done++) {
    const target = SCREENS[nextIndex % SCREENS.length]
    nextIndex += 1
    const start = now()
    ctrl.setScreen(target)
    await doubleRaf()
    switchSamples.push(now() - start)
  }
  await mark('after_switches')

  const openSamples: number[] = []
  const closeSamples: number[] = []
  for (let done = 0; done < dialogs; done++) {
    let start = now()
    ctrl.setDialogOpen(true)
    await doubleRaf()
    openSamples.push(now() - start)
    start = now()
    ctrl.setDialogOpen(false)
    await doubleRaf()
    closeSamples.push(now() - start)
  }
  await mark('after_dialogs')

  const line =
    `{"mode":"memory","switches":${switches},"dialog_cycles":${dialogs},` +
    `"switch_ms":${statsJson(summarize(switchSamples))},` +
    `"dialog_open_ms":${statsJson(summarize(openSamples))},` +
    `"dialog_close_ms":${statsJson(summarize(closeSamples))}}`
  await invoke('print_result', { line })
}
