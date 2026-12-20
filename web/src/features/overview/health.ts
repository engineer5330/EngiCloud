import type { Monitor } from '@/services/api/monitors'
import type { IncidentStats, Server } from '@/types'
export type Condition =
  | 'All systems operational'
  | 'Major outage'
  | 'Partial outage'
  | 'Degraded performance'
  | 'Maintenance'
  | 'Insufficient data'
export const tones: Record<Condition, string> = {
  'All systems operational': 'success',
  'Major outage': 'critical',
  'Partial outage': 'critical',
  'Degraded performance': 'warning',
  Maintenance: 'maintenance',
  'Insufficient data': 'muted',
}
export function health(
  servers: Server[],
  monitors: Monitor[],
  stats: Pick<IncidentStats, 'unresolved' | 'activeCritical'> | undefined,
  now: number,
  fresh: boolean,
) {
  const hosts = servers.filter((s) => s.status !== 'maintenance')
  const checks = monitors.filter((m) => m.status !== 'maintenance' && m.status !== 'paused')
  const maintenance = servers.length > hosts.length || monitors.some((m) => m.status === 'maintenance')
  const expired = (m: Monitor) =>
    m.nextCheck !== null && now > m.nextCheck + Math.max(60000, m.config.timeoutMs * 2)
  const badServers = hosts.filter((s) => s.status === 'offline').length
  const badMonitors = checks.filter((m) => m.status === 'down' && !expired(m)).length
  const slow = checks.filter((m) => m.status === 'slow').length
  const expiring = checks.filter(
    (m) => m.certificate?.status === 'expiring' || m.certificate?.status === 'expired',
  ).length
  const units = hosts.reduce(
    (sum, { serviceSummary: s }) => ({
      total: sum.total + (s?.total ?? 0),
      active: sum.active + (s?.active ?? 0),
      failed: sum.failed + (s?.failed ?? 0),
      unknown: sum.unknown + (s?.unknown ?? 0),
    }),
    { total: 0, active: 0, failed: 0, unknown: 0 },
  )
  const total = hosts.length + checks.length + units.total
  const failed = badServers + badMonitors + units.failed
  function condition(): Condition {
    if (!fresh || !stats) return 'Insufficient data'
    if (failed && failed * 2 >= total) return 'Major outage'
    if (failed || stats.activeCritical) return 'Partial outage'
    if (
      slow ||
      stats.unresolved ||
      hosts.some((s) => s.status === 'warning' || s.status === 'critical') ||
      checks.some((m) => m.certificate && m.certificate.status !== 'valid')
    )
      return 'Degraded performance'
    if (
      (!total && !maintenance) ||
      units.unknown ||
      hosts.some((s) => s.status === 'unknown' || !s.serviceSummary) ||
      checks.some((m) => m.status === 'unknown' || m.lastCheck === null || expired(m))
    )
      return 'Insufficient data'
    if (maintenance) return 'Maintenance'
    return 'All systems operational'
  }
  return {
    condition: condition(),
    units,
    slow,
    expiring,
    online: hosts.filter((s) => !['offline', 'unknown'].includes(s.status)).length,
    available: checks.filter((m) => m.status === 'up' || m.status === 'slow').length,
    hosts: hosts.length,
    checks: checks.length,
  }
}
