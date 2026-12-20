// GET /monitors?limit=500&offset=0 (default limit 500, filters status,type,server,tag,q,incident) -> Monitor[]
// GET /monitors/{id} -> Monitor; POST /monitors body MonitorConfig -> {id:string,secret?:string} once for heartbeat.
// PUT /monitors/{id} body MonitorConfig -> {id:string}; DELETE /monitors/{id} -> 204
// POST /monitors/{id}/check (except heartbeat) -> 202 queued; 429 throttled (10 s)
// PUT /monitors/{id}/secret body {currentPassword:string} -> {secret:string}; DELETE same with body -> 204 revoke
// Public POST /heartbeats/{id} Authorization: Bearer <secret> -> 204
// GET /monitors/{id}/certificate -> Certificate|null
// GET /monitors/{id}/availability?range=24h&bins=48 -> Availability
// GET /monitors/{id}/history?range=24h&bins=48&page=1&limit=50 -> MonitorHistory
// range 1h|6h|24h|7d|30d|90d ; bins 1..180 ; limit 1..100
export type MonitorType = 'http' | 'https' | 'tcp' | 'dns' | 'tls' | 'heartbeat' | 'icmp'
export type MonitorStatus = 'up' | 'slow' | 'down' | 'maintenance' | 'paused' | 'unknown'
export interface MonitorConfig {
  name: string
  type: MonitorType
  address: string // http(s) absolute url without credentials/query/fragment, otherwise host, heartbeat ''
  port?: number
  interval: number // seconds 30,60,120,300,600,900,1800,3600
  timeoutMs: number // 500..20000
  failures: number
  successes: number // 1..10
  serverId?: string
  tags: string[]
  description: string
  ruleId?: string
  maintenance: boolean
  enabled: boolean
  method?: 'GET' | 'HEAD'
  codes?: number[]
  redirects?: number // max 5
  text?: string
  jsonField?: string
  jsonValue?: string // dot separated JSON path
  slowMs?: number
  dnsType?: 'A' | 'AAAA' | 'CNAME' | 'MX' | 'TXT' | 'NS'
  expected?: string[]
  grace?: number // seconds heartbeat 0..86400
  thresholds?: number[] // cert days [30,14,7,3,1], expires always
}
export interface Monitor {
  id: string
  config: MonitorConfig
  status: MonitorStatus
  responseMs: number | null
  code: number | null
  error: string | null
  lastCheck: number | null
  nextCheck: number | null
  lastSuccess: number | null
  incident: boolean
  hasSecret: boolean
  certificate: Certificate | null
  availability: Availability // 30d 30 bins
}
export interface Certificate {
  domain: string
  status: string // 'valid'|'expiring'|'expired'|'notYetValid'|'hostnameMismatch'|'untrusted'|'tls'
  issuer: string | null
  validFrom: number | null
  validUntil: number | null
  days: number | null
  names: string[]
  tls: string | null
  trusted: boolean | null
  checkedAt: number
}
export interface MonitorBin {
  start: number
  end: number
  status: MonitorStatus
  percent: number | null
  count: number
  observedMs: number
  downMs: number
}
export interface Availability {
  percent: number | null
  observedMs: number
  downMs: number
  bins: MonitorBin[]
}
export interface MonitorCheck {
  time: number
  status: MonitorStatus
  responseMs: number | null
  code: number | null
  error: string | null
  records: string[]
  changed: boolean
}
export interface MonitorStats {
  min: number | null
  avg: number | null
  max: number | null
  p50: number | null
  p95: number | null
  p99: number | null
  success: number | null
  errors: Record<string, number>
  codes: Record<string, number>
}
export interface MonitorHistory {
  items: MonitorCheck[]
  total: number
  stats: MonitorStats
  points: (MonitorStats & { time: number })[]
}
// event types monitorDown, http, dns, tls, tcp, slow, certificate, heartbeat
// errors http4xx http5xx refused timeout dns tls expired notYetValid hostnameMismatch untrusted unexpected mismatch redirects blocked unsupported missed
import type { Request } from './contracts'
export type MonitorRange = '1h' | '6h' | '24h' | '7d' | '30d' | '90d'
const path = (id: string) => '/monitors/' + encodeURIComponent(id)
export function monitorApi(request: Request) {
  return {
    capabilities: () => request<{ icmp: boolean }>('/monitors/capabilities'),
    async list() {
      const all: Monitor[] = []
      for (;;) {
        const page = await request<Monitor[]>('/monitors?limit=500&offset=' + all.length)
        all.push(...page)
        if (page.length < 500) return all
      }
    },
    get: (id: string) => request<Monitor>(path(id)),
    create: (input: MonitorConfig) =>
      request<{ id: string; secret?: string }>('/monitors', 'POST', input),
    update: (id: string, input: MonitorConfig) => request<{ id: string }>(path(id), 'PUT', input),
    remove: (id: string) => request(path(id), 'DELETE'),
    check: (id: string) => request(path(id) + '/check', 'POST'),
    renew: (id: string, currentPassword: string) =>
      request<{ secret: string }>(path(id) + '/secret', 'PUT', { currentPassword }),
    revoke: (id: string, currentPassword: string) =>
      request(path(id) + '/secret', 'DELETE', { currentPassword }),
    availability: (id: string, range: MonitorRange) =>
      request<Availability>(path(id) + '/availability?range=' + range + '&bins=48'),
    history: (id: string, range: MonitorRange, page = 1) =>
      request<MonitorHistory>(path(id) + '/history?range=' + range + '&bins=60&limit=25&page=' + page),
  }
}
export type MonitorApi = ReturnType<typeof monitorApi>
