import type { Filters, Row, Sample, Series, Sort, Traffic, Direction } from '@/types'

export const level = (value: number) => (value >= 90 ? 'critical' : value >= 70 ? 'warning' : 'success')
export const total = (value: Traffic, dir: Direction = 'total') =>
  dir === 'total' ? value.rx + value.tx : value[dir]
export const masked = (ip: string, privacy: boolean) => (privacy ? '•••.•••.•••.•••' : ip)
export function summarize(rows: Row[]) {
  const live = rows.filter((r) => !r.server.offlineAt)
  const count = live.length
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
    delta: sum((r) => r.metric.cpu - r.metric.previousCpu) / (count || 1),
    rx: sum((r) => r.metric.rx),
    tx: sum((r) => r.metric.tx),
  }
}
export function aggregate(history: Series[], rows: Row[]) {
  const capacity = new Map(rows.map((r) => [r.server.id, r.server.ram]))
  const samples = new Map<number, { point: Sample; ram: number; n: number }>()
  for (const series of history) {
    const ram = capacity.get(series.id) ?? 0
    for (const p of series.points) {
      const item = samples.get(p.time) ?? {
        point: { ...p, cpu: 0, rx: 0, tx: 0, memory: 0 },
        n: 0,
        ram: 0,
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
