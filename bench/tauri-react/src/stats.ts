// Statistics helpers mirroring bench/bench-rui/src/main.rs: mean plus
// nearest-rank percentiles (p50, p95, p99) over sorted samples.

export interface Summary {
  mean: number
  p50: number
  p95: number
  p99: number
  max: number
}

export function percentile(sorted: number[], p: number): number {
  if (sorted.length === 0) return 0
  const rank = Math.ceil(p * sorted.length)
  return sorted[Math.min(Math.max(rank, 1), sorted.length) - 1]
}

export function summarize(values: number[]): Summary {
  const sorted = [...values].sort((a, b) => a - b)
  const mean =
    sorted.length === 0 ? 0 : sorted.reduce((sum, v) => sum + v, 0) / sorted.length
  return {
    mean,
    p50: percentile(sorted, 0.5),
    p95: percentile(sorted, 0.95),
    p99: percentile(sorted, 0.99),
    max: sorted.length === 0 ? 0 : sorted[sorted.length - 1],
  }
}

/** Formats like Rust's `{:.3}` so the JSON line matches the rust-ui side. */
export function fixed3(value: number): string {
  return value.toFixed(3)
}

/** The JSON object of a summary, matching stats_json in main.rs. */
export function statsJson(summary: Summary): string {
  return (
    `{"mean":${fixed3(summary.mean)},"p50":${fixed3(summary.p50)},` +
    `"p95":${fixed3(summary.p95)},"p99":${fixed3(summary.p99)},"max":${fixed3(summary.max)}}`
  )
}
