import { useLayoutEffect, useMemo, useRef, useState } from 'react'
import {
  ANIM_BOX_COUNT,
  BAR_WIDTHS,
  CARD_COUNT,
  DIALOG_ROWS,
  OVERSCAN,
  ROW_HEIGHT,
  SHAPE_COLORS,
  cardPercent,
  detailBlocks,
  filterRows,
  formControls,
  selectOptions,
} from './generators'

// Screens, dialog and animation overlay of the app shell. Layout, sizes and
// colors mirror bench/bench-rui/src/lib.rs; the CSS lives in style.css.

export function ListScreen({
  query,
  onQuery,
}: {
  query: string
  onQuery: (next: string) => void
}) {
  const items = useMemo(() => filterRows(query), [query])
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

  const first = Math.max(0, Math.floor(scrollTop / ROW_HEIGHT) - OVERSCAN)
  const last = Math.min(
    items.length,
    Math.ceil((scrollTop + viewportHeight) / ROW_HEIGHT) + OVERSCAN,
  )

  return (
    <div className="list-screen">
      <div className="list-search">
        <input
          data-testid="list-search"
          className="input"
          placeholder="Filter rows"
          aria-label="Filter rows"
          value={query}
          onChange={(e) => onQuery(e.target.value)}
        />
      </div>
      <div
        className="list"
        ref={listRef}
        onScroll={(e) => setScrollTop(e.currentTarget.scrollTop)}
      >
        <div className="spacer" style={{ height: items.length * ROW_HEIGHT }}>
          {items.slice(first, last).map((row, offset) => (
            <div
              key={row}
              className="row"
              data-bench-row={row}
              style={{ top: (first + offset) * ROW_HEIGHT }}
            >
              <span>Row {row}</span>
              <span className="badge">#{row}</span>
            </div>
          ))}
        </div>
      </div>
    </div>
  )
}

function FormControl({
  kind,
  label,
  index,
  typeValue,
  onTypeValue,
}: {
  kind: string
  label: string
  index: number
  typeValue: string
  onTypeValue: (next: string) => void
}) {
  const testId = `form-control-${index}`
  switch (kind) {
    case 'text':
      return index === 0 ? (
        <input
          data-testid="form-typing"
          className="input"
          aria-label={label}
          value={typeValue}
          onChange={(e) => onTypeValue(e.target.value)}
        />
      ) : (
        <input
          data-testid={testId}
          className="input"
          aria-label={label}
          placeholder={label}
          defaultValue=""
        />
      )
    case 'checkbox':
      return (
        <div data-testid={testId} className="checkbox" aria-label={label}>
          {index % 2 === 0 && <div className="checkbox-indicator" />}
        </div>
      )
    case 'switch':
      return (
        <div data-testid={testId} className="switch-track" aria-label={label}>
          <div className="switch-thumb" />
        </div>
      )
    case 'select':
      return (
        <div data-testid={testId} className="select-trigger" aria-label={label}>
          {selectOptions(label)[0]}
        </div>
      )
    default:
      return (
        <button
          data-testid={testId}
          className={index % 2 === 0 ? 'btn-primary' : 'btn-secondary'}
        >
          {label}
        </button>
      )
  }
}

export function FormScreen({
  typeValue,
  onTypeValue,
}: {
  typeValue: string
  onTypeValue: (next: string) => void
}) {
  const controls = useMemo(() => formControls(), [])
  return (
    <div className="scroll-area">
      <div className="form-body">
        {controls.map(([kind, label], index) => (
          <div className="form-row" key={index}>
            <div className="form-label">{label}</div>
            <FormControl
              kind={kind}
              label={label}
              index={index}
              typeValue={typeValue}
              onTypeValue={onTypeValue}
            />
          </div>
        ))}
      </div>
    </div>
  )
}

export function DashboardScreen() {
  const cards = useMemo(() => Array.from({ length: CARD_COUNT }, (_, i) => i), [])
  return (
    <div className="scroll-area">
      <div className="card-grid">
        {cards.map((index) => (
          <div key={index} data-testid={`card-${index}`} className="card">
            <div className="card-top">
              <span
                className="card-shape"
                style={{ background: SHAPE_COLORS[index % 4] }}
              />
              <span className="card-title">Card {index}</span>
            </div>
            <div className="card-track">
              <div className="card-bar" style={{ width: BAR_WIDTHS[index % 5] }} />
            </div>
            <span className="card-caption">{cardPercent(index)}%</span>
          </div>
        ))}
      </div>
    </div>
  )
}

export function DetailScreen() {
  const blocks = useMemo(() => detailBlocks(), [])
  return (
    <div className="scroll-area">
      <article className="detail-article">
        {blocks.map((block, index) => (
          <div
            key={index}
            data-testid={`detail-block-${index}`}
            className={block.heading ? 'detail-heading' : 'detail-paragraph'}
          >
            {block.text}
          </div>
        ))}
      </article>
    </div>
  )
}

export function Dialog({ onClose }: { onClose: () => void }) {
  return (
    <>
      <div className="dlg-overlay" data-testid="dlg-overlay" />
      <div className="dlg-layer" data-testid="dlg-layer">
        <div className="dlg-panel" data-testid="dlg-panel">
          <div className="dlg-title" data-testid="dlg-title">
            Benchmark dialog
          </div>
          <p className="dlg-desc" data-testid="dlg-desc">
            Modal with 51 elements for mount and unmount measurement.
          </p>
          {Array.from({ length: DIALOG_ROWS }, (_, index) => (
            <div key={index} className="dlg-row" data-testid={`dlg-row-${index}`}>
              <span>Item {index}</span>
              <span className="badge">#{index}</span>
            </div>
          ))}
          <input
            className="input"
            data-testid="dlg-input"
            aria-label="Comment"
            placeholder="Comment"
            defaultValue=""
          />
          <div className="dlg-footer">
            <button className="btn-secondary" data-testid="dlg-cancel" onClick={onClose}>
              Cancel
            </button>
            <button className="btn-primary" data-testid="dlg-ok" onClick={onClose}>
              OK
            </button>
          </div>
        </div>
      </div>
    </>
  )
}

export function AnimOverlay({ on }: { on: boolean }) {
  return (
    <div className="anim-overlay" data-testid="anim-overlay">
      <div className="anim-grid">
        {Array.from({ length: ANIM_BOX_COUNT }, (_, index) => (
          <div
            key={index}
            data-testid={`anim-box-${index}`}
            className={on ? 'anim-box anim-on' : 'anim-box anim-off'}
          />
        ))}
      </div>
    </div>
  )
}
