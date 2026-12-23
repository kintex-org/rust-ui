import { useEffect, useState } from 'react'
import { flushSync } from 'react-dom'
import {
  SCREENS,
  SCREEN_LABELS,
  shellController,
  type Screen,
} from './shellController'
import {
  AnimOverlay,
  DashboardScreen,
  DetailScreen,
  Dialog,
  FormScreen,
  ListScreen,
} from './screens'

// The app shell: sidebar with the four screens, header, screen area, modal
// dialog and animation overlay. Mirrors bench/bench-rui/src/lib.rs app_view.
// Screen switches unmount the old screen and mount the new one, like the
// keyed For in the rust-ui side.
export function Shell() {
  const [screen, setScreen] = useState<Screen>('list')
  const [query, setQuery] = useState('')
  const [dialogOpen, setDialogOpen] = useState(false)
  const [typeValue, setTypeValue] = useState('')
  const [animOverlay, setAnimOverlay] = useState(false)
  const [animOn, setAnimOn] = useState(false)

  useEffect(() => {
    shellController.current = {
      setScreen: (next) => flushSync(() => setScreen(next)),
      setQuery: (next) => flushSync(() => setQuery(next)),
      setDialogOpen: (next) => flushSync(() => setDialogOpen(next)),
      setTypeValue: (next) => flushSync(() => setTypeValue(next)),
      setAnimOverlay: (next) => flushSync(() => setAnimOverlay(next)),
      setAnimOn: (next) => flushSync(() => setAnimOn(next)),
    }
    return () => {
      shellController.current = null
    }
  }, [])

  return (
    <div className="shell">
      <div className="shell-body">
        <aside className="sidebar">
          <div className="sidebar-title">rust-ui bench</div>
          {SCREENS.map((target) => (
            <button
              key={target}
              data-testid={`nav-${target}`}
              className={target === screen ? 'nav-item active' : 'nav-item'}
              onClick={() => setScreen(target)}
            >
              {SCREEN_LABELS[target]}
            </button>
          ))}
        </aside>
        <main className="main">
          <header className="header">
            <span>{SCREEN_LABELS[screen]}</span>
            <span>bench-rui</span>
          </header>
          <div className="screen-area">
            {screen === 'list' && <ListScreen query={query} onQuery={setQuery} />}
            {screen === 'form' && (
              <FormScreen typeValue={typeValue} onTypeValue={setTypeValue} />
            )}
            {screen === 'dashboard' && <DashboardScreen />}
            {screen === 'detail' && <DetailScreen />}
          </div>
        </main>
      </div>
      {dialogOpen && <Dialog onClose={() => setDialogOpen(false)} />}
      {animOverlay && <AnimOverlay on={animOn} />}
    </div>
  )
}
