import { describe, it, expect } from 'vitest'
import { metricSeries, reading, summarize } from '@/utils/metrics'
import { projection } from '@/utils/quota'
import { day, seedServers } from './seed'
import { history, snapshot, volume } from './simulator'
import { report } from './periods'
import { dailyTraffic, detailedSeries, detailedSnapshot } from './details'

const now = Date.UTC(2026, 2, 14, 12)
const [server] = seedServers(now)

describe('chart values', () => {
  it('uses a minute-old CPU measurement and the common load series across an agent upgrade', () => {
    const metric = {
      ...snapshot(server, now, { rx: 0, tx: 0 }),
      cpu: 80,
      previousCpu: 75,
      cpuMinuteAgo: 20,
    }
    expect(summarize([{ server, metric }]).delta).toBe(60)
    expect(summarize([{ server, metric: { ...metric, cpuMinuteAgo: null } }]).delta).toBeNull()
    const old = { time: 1, load: 10 },
      current = { time: 2, load: 2, extra: { load1: 2 } }
    expect(metricSeries([old, current], 'load').summary).toEqual({ min: 2, max: 10, avg: 6 })
    expect(
      metricSeries(
        [{ time: 1, load: 6, min: { load: 2 }, max: { load: 10 }, extra: { load1: 2 } }],
        'load',
      ).summary,
    ).toEqual({ min: 2, max: 10, avg: 6 })
  })
  it('uses the latest report while preserving the bucket average and legacy fallback', () => {
    const key = 'drive:/data:read'
    const point = { time: 20, cpu: 50, extra: { [key]: 5 }, last: { cpu: 78, [key]: 0 } }
    expect(metricSeries([point], 'cpu').latest).toBe(78)
    const drive = metricSeries([point], key)
    expect(drive.latest).toBe(0)
    expect(drive.data).toEqual([[20, 5]])
    expect(metricSeries([{ ...point, last: undefined }], key).latest).toBe(5)
    expect(metricSeries([point, { time: 30 }], key).latest).toBeNull()
  })
  it('does not bridge a lost report or draw zeroes for missing fields', () => {
    const points = [
      { time: 10, extra: { cpuIdle: 0 } },
      { time: 20, gapBefore: true, extra: { cpuIdle: 1 } },
      { time: 50, extra: { cpuIdle: 2 } },
      { time: 60 },
    ]
    const line = metricSeries(points, 'cpuIdle', 10)
    expect(line.data).toEqual([
      [10, 0],
      [15, null],
      [20, 1],
      [35, null],
      [50, 2],
      [60, null],
    ])
    expect(line.latest).toBeNull()
    expect(line.summary).toEqual({ min: 0, max: 2, avg: 1 })
    expect(metricSeries(points, 'oom').summary).toBeUndefined()
    expect(reading({ time: 60, load: 2 }, 'load1')).toBe(2)
    expect(reading({ time: 60, load: 2 }, 'load5')).toBeNull()
  })
  it('keeps bucket peaks separate and prefers the report-weighted average', () => {
    const data = [
      { time: 10, cpu: 45, min: { cpu: 10 }, max: { cpu: 99 } },
      { time: 20, cpu: 50 },
    ]
    const stats = { min: 10, avg: 49, max: 99 }
    const chart = metricSeries(data, 'cpu', 10, stats)
    expect(chart.data).toEqual([
      [10, 45],
      [20, 50],
    ])
    expect(chart.spikes).toEqual([
      [10, 10],
      [10, 99],
      [10, null],
    ])
    expect(chart.summary).toEqual(stats)
    expect(metricSeries(data, 'cpu', 10).summary).toEqual({ ...stats, avg: 47.5 })
  })
  it('reconciles mock interface counters, drive inodes and latest report', () => {
    const points = history(server, '1h', now)
    const series = detailedSeries(server, points, '1h')
    const last = series.points.at(-1)!
    const current = (time: number) => detailedSnapshot(server, snapshot(server, time, { rx: 0, tx: 0 }))
    const initial = current(now)
    const later = current(now + 5000)
    expect(reading(last, 'net:eth0:rxBytes')).toBe(initial.interfaces[0].rxBytes)
    expect(reading(last, 'drive:/data:inodesUsed')).toBe(initial.drives[1].inodesUsed)
    expect(reading(last, 'net:lo:tx')).toBe(initial.interfaces[1].tx)
    expect(initial.interfaces[1].counted).toBe(false)
    expect(series.stats?.cpu.max).toBeGreaterThanOrEqual(Math.max(...points.map((p) => p.cpu)))
    expect(later.interfaces[0].txBytes).toBe(
      Math.round(volume(server, server.boot, now + 5000).tx * 1e6),
    )
    expect(current(now)).toEqual(initial)
  })
})
describe('traffic', () => {
  it('uses calendar day boundaries through a daylight-saving transition', () => {
    const zone = 'America/New_York'
    const data = dailyTraffic(server, now, zone)
    expect(data).toHaveLength(30)
    expect(data.some((d, i) => i && d.time - data[i - 1].time === day - 3600000)).toBe(true)
    expect(data.at(-1)).toMatchObject(report(server, now, zone).today)
  })
  it('projects the selected direction over the monitored part of the billing period', () => {
    const quota = { ...server.quota, direction: 'tx' as const, gb: 1 }
    const data = {
      ...report(server, now, 'UTC'),
      period: { rx: 800, tx: 500 },
      from: now - 8 * day,
      until: now + 2 * day,
    }
    expect(projection(data, quota, now, now - day)).toEqual({
      used: 500,
      percent: 50,
      remaining: 500,
      perDay: 500,
      dailyBudget: 250,
      estimate: 1500,
      exhaustedAt: now + day,
    })
    expect(projection(data, quota, now + 1.5 * day).dailyBudget).toBe(1000)
    expect(projection(data, quota, data.until).dailyBudget).toBeUndefined()
    expect(projection(data, quota, now).exhaustedAt).toBeUndefined()
    expect(projection(data, quota, now, now).estimate).toBeUndefined()
    expect(projection(data, { ...quota, direction: 'total' }, now)).toMatchObject({
      remaining: 0,
      dailyBudget: 0,
      exhaustedAt: undefined,
    })
  })
})
