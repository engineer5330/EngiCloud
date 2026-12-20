import type { Monitor, MonitorStatus, MonitorType, MonitorConfig } from '@/services/api/monitors'
import type { Key, Translate } from '@/locales'
import { number } from '@/utils/format'

export const names: Record<MonitorType, string> = {
  https: 'HTTPS',
  http: 'HTTP',
  tcp: 'TCP',
  dns: 'DNS',
  tls: 'TLS',
  heartbeat: 'Heartbeat',
  icmp: 'ICMP',
}
export const states: Record<MonitorStatus, Key> = {
  up: 'Up',
  down: 'Down',
  slow: 'Slow',
  paused: 'Paused',
  unknown: 'Insufficient data',
  maintenance: 'Maintenance',
}
export const colors: Record<MonitorStatus, string> = {
  up: 'success',
  down: 'critical',
  slow: 'warning',
  maintenance: 'maintenance',
  unknown: 'muted',
  paused: 'muted',
}
const reasons: Record<string, Key> = {
  http4xx: 'HTTP 4xx',
  http5xx: 'HTTP 5xx',
  refused: 'Connection refused',
  timeout: 'Connection timeout',
  dns: 'DNS resolution failed',
  tls: 'TLS handshake failed',
  expired: 'Certificate expired',
  notYetValid: 'Certificate not yet valid',
  hostnameMismatch: 'Domain mismatch',
  untrusted: 'Untrusted chain',
  unexpected: 'Unexpected response',
  mismatch: 'Content mismatch',
  redirects: 'Too many redirects',
  blocked: 'Address blocked',
  unsupported: 'Unsupported',
  missed: 'Missing heartbeat',
  valid: 'Valid',
  expiring: 'Expiring',
}
export const reason = (code: string | null, t: Translate) =>
  code && Object.hasOwn(reasons, code) ? t(reasons[code]) : code || '—'
export const percent = (value: number | null) => (value == null ? '—' : number(value, 3) + '%')
export const latency = (value: number | null, t: Translate) =>
  value == null ? '—' : number(value, 1) + ' ' + t('ms')
export const split = (raw: string) =>
  Array.from(
    new Set(
      raw
        .split(',')
        .map((s) => s.trim())
        .filter(Boolean),
    ),
  )
export const isHttp = (type: MonitorType) => type === 'https' || type === 'http'
export const hasTLS = (type: MonitorType) => type === 'https' || type === 'tls'
export function summary(rows: Monitor[]) {
  const count = (status: MonitorStatus) => rows.filter((r) => r.status === status).length
  const times = rows.flatMap((r) =>
    r.responseMs != null && r.status !== 'paused' ? [r.responseMs] : [],
  )
  const observed = rows.reduce((sum, r) => sum + r.availability.observedMs, 0)
  const down = rows.reduce((sum, r) => sum + r.availability.downMs, 0)
  return {
    count,
    average: times.length ? times.reduce((sum, n) => sum + n, 0) / times.length : null,
    percent: observed ? (100 * (observed - down)) / observed : null,
  }
}
export const filters = { q: '', status: '', type: '', server: '', tag: '', incident: '' }
export function filtered(rows: Monitor[], f: typeof filters, privacy: boolean) {
  const q = f.q.trim().toLowerCase()
  return rows.filter(
    ({ config: c, status, incident }) =>
      (!f.status || f.status === status) &&
      (!f.type || f.type === c.type) &&
      (!f.server || f.server === c.serverId) &&
      (!f.tag || c.tags.includes(f.tag)) &&
      (!f.incident || incident === (f.incident === 'yes')) &&
      (!q || [c.name, privacy ? '' : c.address, ...c.tags].some((s) => s.toLowerCase().includes(q))),
  )
}
export function validate(c: MonitorConfig): Key | undefined {
  const http = isHttp(c.type)
  if (!c.name.trim() || c.tags.length > 32 || c.tags.some((tag) => tag.length > 64))
    return 'Check the name and tags.'
  if (c.type === 'heartbeat') return
  if (http) {
    try {
      const url = new URL(c.address)
      if (url.protocol !== c.type + ':' || url.username || url.password || /[?#]/.test(c.address))
        return 'Use a matching URL without credentials, query or fragment.'
    } catch {
      return 'Use a matching URL without credentials, query or fragment.'
    }
    if (
      !c.codes?.length ||
      c.codes.length > 32 ||
      c.codes.some((code) => !Number.isInteger(code) || code < 100 || code > 599)
    )
      return 'Enter HTTP codes from 100 to 599.'
  } else if (!c.address || c.address.length > 253 || /[\s/?#@]/.test(c.address))
    return 'Enter a valid host.'
  if (c.slowMs != null && c.slowMs > c.timeoutMs) return 'The slow threshold exceeds the timeout.'
  if (
    c.thresholds &&
    (c.thresholds.length > 16 || c.thresholds.some((n) => !Number.isInteger(n) || n < 1 || n > 3650))
  )
    return 'Enter up to 16 thresholds from 1 to 3650 days.'
  if (c.expected && (c.expected.length > 16 || c.expected.some((s) => s.length > 256)))
    return 'Enter up to 16 records of 256 characters each.'
}
