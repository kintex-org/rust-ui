import { createRoot } from 'react-dom/client'
import { App } from './App'
import { Shell } from './Shell'
import { launchConfig } from './config'
import { callbacks } from './controller'
import { runShellMode } from './modes'
import { runMode } from './perf'
import './style.css'

// The mode is injected by the Rust main via an initialization script, so it
// is known synchronously before the first render: legacy modes (startup,
// scroll, idle) render the original measurement UI, the shell modes render
// the app shell. This keeps the legacy startup measurement free of any
// extra roundtrip and avoids mounting two UIs.
const config = launchConfig()
const legacy =
  config.mode === 'startup' || config.mode === 'scroll' || config.mode === 'idle'

const mountStart = performance.now()
createRoot(document.getElementById('root')!).render(legacy ? <App /> : <Shell />)

// Double rAF: the second callback runs after the mounted UI has painted once.
requestAnimationFrame(() => {
  callbacks.raf += 1
  requestAnimationFrame(() => {
    callbacks.raf += 1
    if (legacy) {
      void runMode(config, mountStart)
    } else {
      void runShellMode(config)
    }
  })
})
