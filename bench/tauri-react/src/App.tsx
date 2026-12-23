import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { flushSync } from 'react-dom'
import { controller } from './controller'
import { OVERSCAN, ROW_COUNT, ROW_HEIGHT } from './rows'

// Same UI as bench/perf/src/lib.rs: header bar plus a virtualized list of
// ROW_COUNT rows (label left, badge right), hand-written windowing with only
// the visible rows plus overscan in the DOM.
export function App() {
  const [scrollTop, setScrollTop] = useState(0)
  const [viewportHeight, setViewportHeight] = useState(0)
  const listRef = useRef<HTMLDivElement>(null)

  useLayoutEffect(() => {
    const el = listRef.current
    if (!el) return
    const measure = () => setViewportHeight(el.clientHeight)
    measure()
    window.addEventListener('resize', measure)
    return () => window.removeEventListener('resize', measure)
  }, [])

  useEffect(() => {
    controller.current = {
      scrollToRow(row: number) {
        const el = listRef.current
        if (!el) return
        const top = row * ROW_HEIGHT
        // Synchronous commit so the frame work is measurable inside the
        // rAF callback; the scroll event that follows re-sets the same
        // state and bails out.
        flushSync(() => setScrollTop(top))
        el.scrollTop = top
      },
      forceLayout() {
        void listRef.current?.offsetHeight
      },
    }
    return () => {
      controller.current = null
    }
  }, [])

  const first = Math.max(0, Math.floor(scrollTop / ROW_HEIGHT) - OVERSCAN)
  const last = Math.min(
    ROW_COUNT,
    Math.ceil((scrollTop + viewportHeight) / ROW_HEIGHT) + OVERSCAN,
  )
  const rows: number[] = []
  for (let i = first; i < last; i++) rows.push(i)

  return (
    <div className="app">
      <div className="header">
        <span>rust-ui perf</span>
        <span>{ROW_COUNT} rows</span>
      </div>
      <div
        className="list"
        ref={listRef}
        onScroll={(e) => setScrollTop(e.currentTarget.scrollTop)}
      >
        <div className="spacer" style={{ height: ROW_COUNT * ROW_HEIGHT }}>
          {rows.map((i) => (
            <div key={i} className="row" style={{ top: i * ROW_HEIGHT }}>
              <span>Row {i}</span>
              <span className="badge">#{i}</span>
            </div>
          ))}
        </div>
      </div>
    </div>
  )
}
