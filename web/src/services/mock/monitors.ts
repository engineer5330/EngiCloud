import type {
  MonitorApi,
  Monitor,
  MonitorConfig,
  MonitorRange,
  MonitorStats,
  MonitorBin,
  MonitorStatus,
  MonitorCheck,
} from '../api/monitors'
import type { Incident, IncidentStats } from '@/types'
import { day } from './seed'

const base: MonitorConfig = {
  name: 'Website',
  address: 'https://www.example.com',
  type: 'https',
  interval: 60,
  timeoutMs: 5000,
  failures: 3,
  successes: 2,
  tags: ['production'],
  description: '',
  enabled: true,
  maintenance: false,
  method: 'GET',
  codes: [200],
  slowMs: 1000,
  redirects: 3,
  thresholds: [30, 14, 7, 3, 1],
}
const spans: Record<MonitorRange, number> = {
  '1h': 3600000,
  '6h': 21600000,
  '24h': day,
  '7d': 7 * day,
  '30d': 30 * day,
  '90d': 90 * day,
}
function series(end: number, span: number, status: MonitorStatus, interval: number, count = 30) {
  const bins = Array.from({ length: count }, (_, i): MonitorBin => {
    const up = status === 'up' || status === 'slow' || status === 'down'
    const slice = span / count
    const finish = end - slice * (count - 1 - i)
    const down = up && status === 'down' ? Math.min(slice, Math.max(0, finish - end + 3600000)) : 0
    return {
      start: Math.round(finish - slice),
      end: Math.round(finish),
      status: down ? 'down' : status === 'down' ? 'up' : status,
      percent: up ? 100 * (1 - down / slice) : null,
      count: up ? Math.floor(slice / (interval * 1000)) : 0,
      observedMs: up ? Math.round(slice) : 0,
      downMs: Math.round(down),
    }
  })
  const observedMs = bins.reduce((sum, b) => sum + b.observedMs, 0),
    downMs = bins.reduce((sum, b) => sum + b.downMs, 0)
  return { percent: observedMs ? 100 * (1 - downMs / observedMs) : null, observedMs, downMs, bins }
}
function sample(id: string, config: MonitorConfig, status: MonitorStatus, now: number): Monitor {
  const heartbeat = config.type === 'heartbeat'
  const secure = config.type === 'https' || config.type === 'tls'
  const days = id === 'edge' ? 4 : 64
  const domain = secure
    ? config.type === 'tls'
      ? config.address
      : new URL(config.address).hostname
    : ''
  const http = ['http', 'https'].includes(config.type)
  const checked = status !== 'unknown'
  const down = status === 'down'
  const lastSuccess = checked ? now - (down ? 3600000 : 0) : null
  return {
    id,
    config,
    status,
    responseMs: heartbeat || !checked ? null : status === 'slow' ? 1642 : down ? 318 : 124,
    code: http && checked ? (down ? 502 : 200) : null,
    error: down ? (heartbeat ? 'missed' : 'http5xx') : null,
    lastCheck: heartbeat ? lastSuccess : checked ? now : null,
    nextCheck: config.enabled ? now + config.interval * 1000 : null,
    lastSuccess,
    incident: down || status === 'slow' || days === 4,
    hasSecret: heartbeat,
    certificate:
      secure && checked
        ? {
            domain,
            status: days === 4 ? 'expiring' : 'valid',
            issuer: 'Example CA',
            validFrom: now - (90 - days) * day,
            validUntil: now + days * day,
            days,
            names: [domain],
            tls: 'TLS 1.3',
            trusted: true,
            checkedAt: now,
          }
        : null,
    availability: series(now, 30 * day, status, config.interval),
  }
}
export function monitorSimulation(
  now: number,
  active: (m: Monitor) => boolean,
  events: () => Incident[],
): MonitorApi {
  let rows = [
    sample('website', { ...base, serverId: 'de-01' }, 'up', now),
    sample('gateway', { ...base, name: 'Gateway', address: 'https://api.example.com' }, 'down', now),
    sample(
      'search',
      { ...base, name: 'Search API', address: 'https://search.example.com' },
      'slow',
      now,
    ),
    sample(
      'edge',
      { ...base, name: 'Edge TLS', type: 'tls', address: 'edge.example.com', port: 443 },
      'up',
      now,
    ),
    sample(
      'backup',
      {
        ...base,
        name: 'Nightly backup',
        address: '',
        type: 'heartbeat',
        grace: 300,
        interval: 900,
        tags: ['backup'],
      },
      'down',
      now,
    ),
  ]
  let sequence = 0
  function find(id: string) {
    const item = rows.find((m) => m.id === id)
    if (!item) throw new Error('404')
    return item
  }
  const display = (row: Monitor): Monitor => ({
    ...row,
    status: !row.config.enabled
      ? 'paused'
      : row.config.maintenance || active(row)
        ? 'maintenance'
        : row.status,
  })
  const replace = (id: string, change: Partial<Monitor>) => {
    rows = rows.map((row) => (row.id === id ? { ...row, ...change } : row))
  }
  return {
    async capabilities() {
      return { icmp: false }
    },
    async list() {
      return rows.map(display)
    },
    async get(id) {
      return display(find(id))
    },
    async create(config) {
      const id = 'demo-' + ++sequence
      rows = [sample(id, config, 'unknown', Date.now()), ...rows]
      return { id }
    },
    async update(id, config) {
      const row = find(id)
      if (row.config.address !== config.address || row.config.type !== config.type)
        replace(id, sample(id, config, 'unknown', Date.now()))
      else
        replace(id, { config, nextCheck: config.enabled ? Date.now() + config.interval * 1000 : null })
      return { id }
    },
    async remove(id) {
      rows = rows.filter((m) => m.id !== id)
      for (const e of events())
        if (e.monitorId === id && !e.ended) {
          e.ended = Date.now()
          e.status = 'resolved'
        }
    },
    async check(id) {
      const row = find(id)
      replace(id, sample(id, row.config, row.status === 'unknown' ? 'up' : row.status, Date.now()))
    },
    async renew(id) {
      replace(id, { hasSecret: true })
      return { secret: '' }
    },
    async revoke(id) {
      replace(id, { hasSecret: false })
    },
    async availability(id, range) {
      const row = find(id)
      return series(row.lastCheck ?? now, spans[range], row.status, row.config.interval, 48)
    },
    async history(id, range, page = 1) {
      const row = find(id),
        end = row.lastCheck ?? now
      const heartbeat = row.config.type === 'heartbeat'
      const total = row.lastCheck
        ? Math.floor(Math.min(30 * day, spans[range]) / (row.config.interval * 1000))
        : 0
      const offset = (page - 1) * 25
      function reading(time: number): MonitorCheck {
        const down = row.status === 'down' && !heartbeat && time > end - 3600000
        return {
          time,
          status: down ? 'down' : row.status === 'slow' ? 'slow' : 'up',
          code: row.code ? (down ? 502 : 200) : null,
          error: down ? row.error : null,
          records: row.config.expected ?? [],
          changed: false,
          responseMs:
            row.responseMs == null
              ? null
              : Math.round(
                  (down || row.status !== 'down' ? row.responseMs : 133) *
                    (1 + 0.2 * Math.sin(time / 57321)),
                ),
        }
      }
      const items = Array.from({ length: Math.max(0, Math.min(25, total - offset)) }, (_, i) =>
        reading(end - (offset + i) * row.config.interval * 1000),
      )
      function stats(value: MonitorCheck): MonitorStats {
        const avg = value.responseMs
        const factor = (k: number) => (avg == null ? null : Math.round(k * avg))
        return {
          min: factor(0.72),
          max: factor(1.23),
          avg,
          p50: factor(0.99),
          p95: factor(1.12),
          p99: factor(1.19),
          success: !total ? null : value.error ? 0 : 100,
          errors: value.error ? { [value.error]: 1 } : {},
          codes: value.code ? { [value.code]: 1 } : {},
        }
      }
      const count = Math.min(60, total)
      const points = Array.from({ length: count }, (_, i) => {
        const time = end - Math.round((spans[range] * (count - 1 - i)) / count)
        return { time, ...stats(reading(time)) }
      })
      const summary = stats(reading(end))
      if (total && row.error && !heartbeat) {
        const failed = Math.min(total, Math.floor(3600 / row.config.interval))
        summary.success = (100 * (total - failed)) / total
        summary.errors = { [row.error]: failed }
        if (row.code) summary.codes = { 200: total - failed, [row.code]: failed }
      }
      return { total, items, stats: summary, points }
    },
  }
}
export function stats(all: Incident[]): IncidentStats {
  const events = all.filter((e) => e.type !== 'online')
  const now = Date.now()
  const elapsed = events.map((e) => (e.ended ?? now) - e.started)
  const unresolved = events.filter((e) => !e.ended)
  const active = unresolved.filter((e) => e.status === 'active').length
  const activeCritical = unresolved.filter((e) => e.severity === 'critical').length
  const durations = events.flatMap((e) => (e.ended ? [e.ended - e.started] : []))
  const mean = (a: number[]) => (a.length ? a.reduce((sum, x) => sum + x, 0) / a.length : null)
  function top(ids: string[]) {
    return [...new Set(ids)]
      .map((id) => ({ id, count: ids.filter((x) => x === id).length }))
      .sort((a, b) => b.count - a.count)
      .slice(0, 5)
  }
  return {
    active,
    activeCritical,
    unresolved: unresolved.length,
    total: events.length,
    critical: events.filter((e) => e.severity === 'critical').length,
    averageMs: mean(elapsed),
    longestMs: elapsed.length ? Math.max(...elapsed) : null,
    mttr: mean(durations),
    mtta: mean(events.flatMap((e) => (e.acknowledgedAt ? [e.acknowledgedAt - e.started] : []))),
    servers: top(events.map((e) => e.serverId).filter(Boolean)),
    monitors: top(events.flatMap((e) => (e.monitorId ? [e.monitorId] : []))),
  }
}
