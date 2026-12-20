import type { Filters, Row, Sample, Series, Sort, Traffic, Direction } from '@/types'

export const level = (value: number) => (value >= 90 ? 'critical' : value >= 70 ? 'warning' : 'success')
export const total = (value: Traffic, dir: Direction = 'total') =>
  dir === 'total' ? value.rx + value.tx : value[dir]
export const masked = (ip: string, privacy: boolean) => (privacy ? '•••.•••.•••.•••' : ip)
export function summarize(rows: Row[]) {
  const live = rows.filter((r) => !r.server.offlineAt)
  const count = live.length
  const changes = live.flatMap(({ metric }) =>
    metric.cpuMinuteAgo == null ? [] : [metric.cpu - metric.cpuMinuteAgo],
  )
  const sum = (fn: (r: Row) => number) => live.reduce((a, r) => a + fn(r), 0)
  const ram = sum((r) => r.server.ram)
  const used = sum((r) => (r.server.ram * r.metric.memory) / 100)
  const month = rows.reduce((t, r) => ({ rx: t.rx + r.metric.month.rx, tx: t.tx + r.metric.month.tx }), {
    rx: 0,
    tx: 0,
  })
  return {
    count,
    offline: rows.length - count,
    ram,
    used,
    memory: ram ? (used / ram) * 100 : 0,
    month,
    cpu: sum((r) => r.metric.cpu) / (count || 1),
    delta:
      changes.length === count && count > 0
        ? changes.reduce((sum, change) => sum + change, 0) / count
        : null,
    rx: sum((r) => r.metric.rx),
    tx: sum((r) => r.metric.tx),
  }
}
export function aggregate(history: Series[], rows: Row[]) {
  const capacity = new Map(rows.map((r) => [r.server.id, r.server.ram]))
  const samples = new Map<number, { point: Sample; ram: number; n: number }>()
  for (const series of history) {
    const ram = capacity.get(series.id) ?? 0
    for (const [i, p] of series.points.entries()) {
      const item = samples.get(p.time) ?? {
        point: { ...p, cpu: 0, rx: 0, tx: 0, memory: 0 },
        n: 0,
        ram: 0,
      }
      if (i && hasGap(series.points[i - 1], p, series.step)) item.point.gapBefore = true
      if (item.n) {
        // Peaks from different hosts may not coincide.
        delete item.point.min
        delete item.point.max
        delete item.point.last
        delete item.point.extra
      }
      item.n++
      item.ram += ram
      item.point.rx += p.rx
      item.point.tx += p.tx
      item.point.memory += p.memory * ram
      item.point.cpu += p.cpu
      samples.set(p.time, item)
    }
  }
  return Array.from(samples.values(), ({ point, n, ram }) => ({
    ...point,
    cpu: point.cpu / n,
    memory: point.memory / (ram || 1),
  })).sort((a, b) => a.time - b.time)
}
export const clearFilters: Filters = { query: '', status: '', country: '', tag: '' }
export function matches(row: Row['server'], query: string, privacy: boolean) {
  return [row.name, privacy ? '' : row.ip, ...row.tags].some((s) =>
    s.toLowerCase().includes(query.trim().toLowerCase()),
  )
}
export function filterRows(rows: Row[], filters: Filters, sort: Sort | null, privacy: boolean) {
  const { status, country, tag, query } = filters
  const list = rows.filter(
    ({ server: s }) =>
      (!status || s.status === status) &&
      (!country || s.country === country) &&
      (!tag || s.tags.includes(tag)) &&
      matches(s, query, privacy),
  )
  if (sort) {
    const { key, desc } = sort
    const value = ({ server, metric }: Row) =>
      key === 'name' || key === 'city' || key === 'status'
        ? server[key]
        : server.offlineAt
          ? -1
          : metric[key]
    list.sort((a, b) => {
      const l = value(a),
        r = value(b)
      return (
        (desc ? -1 : 1) *
        (typeof l === 'number'
          ? l - Number(r)
          : l.localeCompare(String(r), undefined, { numeric: true }))
      )
    })
  }
  return list
}

export type ChartPoint = Partial<Sample> & Pick<Sample, 'time'>
export type MetricStats = { min: number; avg: number; max: number }

export function reading(point: ChartPoint, key: string) {
  // Legacy agents only reported the one-minute load.
  const value = point.extra?.[key] ?? (key === 'load1' ? point.load : point[key as keyof Sample])
  return typeof value === 'number' && Number.isFinite(value) ? value : null
}

export function hasGap(previous: ChartPoint, current: ChartPoint, step?: number) {
  return Boolean(current.gapBefore || (step && current.time - previous.time > step * 1.5))
}

// A null timestamped inside a gap keeps both bordering observations visible.
export function metricSeries(points: ChartPoint[], key: string, step?: number, stats?: MetricStats) {
  const data: [number, number | null][] = []
  const spikes: [number, number | null][] = []
  let sum = 0,
    count = 0,
    min = Infinity,
    max = -Infinity
  for (const [i, p] of points.entries()) {
    if (i && hasGap(points[i - 1], p, step)) data.push([(p.time + points[i - 1].time) / 2, null])
    const value = reading(p, key)
    data.push([p.time, value])
    if (value === null) continue
    const low = p.min?.[key] ?? value,
      high = p.max?.[key] ?? value
    if (low !== high) spikes.push([p.time, low], [p.time, high], [p.time, null])
    sum += value
    count++
    min = Math.min(min, low)
    max = Math.max(max, high)
  }
  // Core knows how many individual reports went into each bucket.
  const summary = count ? (stats ?? { min, max, avg: sum / count }) : undefined
  return { data, spikes, summary, latest: points.at(-1)?.last?.[key] ?? data.at(-1)?.[1] }
}
