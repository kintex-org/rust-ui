// Launch configuration injected by the Rust main via an initialization
// script (window.__BENCH_CONFIG__) before the first render.

export interface LaunchConfig {
  mode: string
  frames: number
  seconds: number
  rounds: number
  cycles: number
  switches: number
  dialogs: number
}

export function launchConfig(): LaunchConfig {
  const config = (window as unknown as { __BENCH_CONFIG__?: LaunchConfig }).__BENCH_CONFIG__
  if (!config) {
    throw new Error('window.__BENCH_CONFIG__ is missing; launch through the Rust binary')
  }
  return config
}
