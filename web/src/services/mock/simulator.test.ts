import { describe, it, expect } from 'vitest'
import { aggregate, clearFilters, filterRows, level, summarize } from '@/utils/metrics'
import { seedServers } from './seed'
import { history, sample, snapshot, volume } from './simulator'
import { boundaries, report } from './periods'

const now = Date.UTC(2026, 11, 17, 10, 20)
const servers = seedServers(now)
const s = servers[0]
const rows = servers.map((server) => ({
  server,
  metric: snapshot(server, now, report(server, now, 'UTC').month),
}))
describe('monitoring model', () => {
  it('uses consistent point-in-time totals, excluding disconnected hosts from rates', () => {
    const data = summarize(rows)
    expect(data.count).toBe(7)
    expect(data.ram).toBe(144)
    const points = aggregate(
      servers.filter((s) => !s.offlineAt).map((s) => ({ id: s.id, points: history(s, 'live', now) })),
      rows,
    )
    expect(points).toHaveLength(121)
    expect(points.at(-1)?.rx).toBeCloseTo(data.rx)
    expect(points.at(-1)?.memory).toBeCloseTo(data.memory)
    expect(points.at(-1)?.cpu).toBeCloseTo(data.cpu)
    expect(summarize([]).cpu).toBe(0)
  })
  it('keeps offline samples and traffic frozen', () => {
    const offline = servers[5]
    expect(history(offline, 'live', now + 50000)).toEqual(history(offline, 'live', now))
    expect(volume(offline, now, now + 5000)).toEqual({ rx: 0, tx: 0 })
    expect(snapshot(s, now + 5000, rows[0].metric.month).uptime - rows[0].metric.uptime).toBe(5000)
  })
  it('integrates the same rates over ticks, partial and full blocks', () => {
    const start = now + 2340,
      end = now + 902550
    let rx = 0,
      tx = 0
    for (let time = start; time < end;) {
      const dt = Math.min(end - time, 5000 - (time % 5000))
      const p = sample(s, time)
      rx += (p.rx * dt) / 1000
      tx += (p.tx * dt) / 1000
      time += dt
    }
    expect(volume(s, start, end).rx).toBeCloseTo(rx, 7)
    expect(volume(s, start, end).tx).toBeCloseTo(tx, 7)
  })
  it('honors billing days and time zone shifts', () => {
    const times = boundaries(Date.UTC(2026, 0, 1, 1), 'America/New_York', 15)
    expect(times.from).toEqual(Date.UTC(2025, 11, 15, 5))
    expect(times.until).toEqual(Date.UTC(2026, 0, 15, 5))
    expect(report(s, now, 'UTC').month).toEqual(report(s, now, 'UTC').period)
  })
  it('handles resource thresholds, including their boundaries', () => {
    expect([0, 69, 70, 89, 90, 100].map(level)).toEqual([
      'success',
      'success',
      'warning',
      'warning',
      'critical',
      'critical',
    ])
  })
  it('filters by all fields, hides IP matches in privacy mode and sorts by load', () => {
    const filter = (query: string, privacy = false) =>
      filterRows(rows, { ...clearFilters, query }, null, privacy)
    expect(filter(' de-')).toHaveLength(2)
    expect(filter('EDGE')).toHaveLength(2)
    expect(filter(s.ip)).toHaveLength(1)
    expect(filter(s.ip, true)).toHaveLength(0)
    expect(
      filterRows(rows, { query: '', country: 'DE', status: 'online', tag: 'db' }, null, false)[0].server
        .name,
    ).toBe('DE-02')
    expect(filterRows(rows, clearFilters, { key: 'cpu', desc: true }, false)[0].server.name).toBe(
      'NL-01',
    )
  })
})
