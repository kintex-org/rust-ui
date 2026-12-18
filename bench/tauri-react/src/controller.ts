// Handle through which the perf driver (perf.ts) steers the mounted list.
// App.tsx publishes the implementation once the component has mounted.
export interface PerfController {
  /** Scrolls so that `row` sits at the top of the viewport (ScrollAlign::Start). */
  scrollToRow(row: number): void
  /** Reads a layout property to force style and layout after a DOM update. */
  forceLayout(): void
}

export const controller: { current: PerfController | null } = { current: null }

// Counts of JavaScript task callbacks since mount. The web side has no
// event-loop wakeup counter like rust-ui's FrameStats, so the JSON output
// reports these instead (see docs/content/5.reference/benchmark-tauri-react.md).
export const callbacks = { raf: 0, timers: 0 }
