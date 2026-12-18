// Handle through which the shell mode drivers (modes.ts) steer the mounted
// app shell. Shell.tsx publishes the implementation once mounted; every
// setter commits synchronously via flushSync so the frame work is measurable
// inside the driver.

export type Screen = 'list' | 'form' | 'dashboard' | 'detail'

export const SCREENS: Screen[] = ['list', 'form', 'dashboard', 'detail']

export const SCREEN_LABELS: Record<Screen, string> = {
  list: 'List',
  form: 'Form',
  dashboard: 'Dashboard',
  detail: 'Detail',
}

export interface ShellController {
  setScreen(screen: Screen): void
  setQuery(query: string): void
  setDialogOpen(open: boolean): void
  setTypeValue(value: string): void
  setAnimOverlay(open: boolean): void
  setAnimOn(on: boolean): void
}

export const shellController: { current: ShellController | null } = { current: null }
