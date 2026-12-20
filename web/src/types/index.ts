export type Locale = 'en' | 'ru'
export type Theme = 'light' | 'dark' | 'system'
export type View = 'grid' | 'table'
export const statuses = ['online', 'warning', 'critical', 'unknown', 'offline', 'maintenance'] as const
export type Status = (typeof statuses)[number]
export const ranges = ['live', '1h', '6h', '24h', '7d', '30d'] as const
export type Range = (typeof ranges)[number]
export const rangeSpan = {
  live: 600000,
  '1h': 3600000,
  '6h': 21600000,
  '24h': 86400000,
  '7d': 604800000,
  '30d': 2592000000,
  '90d': 7776000000,
}
export const eventTypes = [
  'offline',
  'online',
  'cpu',
  'memory',
  'disk',
  'traffic',
  'reboot',
  'inodes',
  'pressure',
  'oom',
  'swap',
  'load',
  'ioWait',
  'steal',
  'forecast',
  'backup',
  'setup',
  'delivery',
  'monitorDown',
  'http',
  'dns',
  'tls',
  'tcp',
  'slow',
  'certificate',
  'heartbeat',
  'serviceStopped',
  'serviceFailed',
  'serviceRestart',
  'serviceFrequent',
  'serviceAutostart',
] as const
export type EventType = (typeof eventTypes)[number]
export type Severity = 'critical' | 'warning' | 'info'
export type IncidentStatus = 'active' | 'acknowledged' | 'resolved'
export type Direction = 'rx' | 'tx' | 'total'

export type Resource = 'cpu' | 'memory' | 'disk' | 'inodes' | 'pressure'
export interface Threshold {
  warning: number
  critical: number
  recovery: number
  duration: number
  closeDelay: number
}
export type Thresholds = Partial<Record<Resource, Threshold>>
export interface Quota {
  levels?: number[]
  gb: number
  day: number
  direction: Direction
}
export interface ServerInfo {
  name: string
  country: string
  city: string
  provider: string
  tags: string[]
  description: string
  os: string
  arch: string
}
export interface ServerConfig extends ServerInfo {
  thresholds?: Thresholds
  maintenance: boolean
  notifications: boolean
  quota: Quota
}
export interface Server extends ServerConfig {
  lastReportAt?: number
  agentUpdate?: boolean
  agentCompatible?: boolean
  reasons?: Incident[]
  scheduledMaintenance?: boolean
  serviceSummary?: { total: number; active: number; failed: number; unknown: number }
  setupMaintenance?: boolean
  id: string
  ip: string
  status: Status
  ram: number
  disk: number
  cores: number
  model: string
  frequency: number
  boot: number
  since: number
  offlineAt?: number
  seed?: number
}
export interface Traffic {
  rx: number
  tx: number
}
export interface Sample extends Traffic {
  extra?: Record<string, number>
  gapBefore?: boolean
  min?: Record<string, number>
  max?: Record<string, number>
  last?: Record<string, number>
  time: number
  cpu: number
  memory: number
  disk: number
  read: number
  write: number
  load: number
  swap: number
}
export interface Snapshot extends Sample {
  system: {
    hostname: string
    kernel: string
    virtualization: string
    swap: number
    agent: string
    zone: string
  }
  interfaces: {
    name: string
    ip: string
    connections: number
    errors: number
    rx?: number
    tx?: number
    rxBytes?: number
    txBytes?: number
    dropped?: number
    counted?: boolean
    ifIndex?: number
  }[]
  drives: {
    name: string
    mount: string
    fs: string
    capacity: number
    used: number
    read: number
    write: number
    iops: number
    ioAvailable?: boolean
    inodesTotal?: number
    inodesUsed?: number
    inodesFree?: number
  }[]
  id: string
  uptime: number
  previousCpu: number
  cpuMinuteAgo?: number | null
  month: Traffic
}
export interface Series {
  resources?: string[]
  resourcesTruncated?: boolean
  stats?: Record<string, { min: number; max: number; avg: number }>
  step?: number
  id: string
  points: Sample[]
}
export interface TrafficReport {
  daily?: (Traffic & { time: number })[]
  today: Traffic
  yesterday: Traffic
  week: Traffic
  month: Traffic
  lastMonth: Traffic
  period: Traffic
  from: number
  until: number
}
export interface IncidentStats {
  active: number
  activeCritical: number
  unresolved: number
  total: number
  critical: number
  averageMs: number | null
  mttr: number | null
  mtta: number | null
  longestMs: number | null
  servers: { id: string; count: number }[]
  monitors: { id: string; count: number }[]
}
export interface TimelineEntry {
  time: number
  kind: string
  detail: string
}
export interface Incident {
  source?: string
  monitorId?: string
  label?: string
  acknowledgedAt?: number
  id: string
  serverId: string
  type: EventType
  severity: Severity
  started: number
  ended?: number
  status: IncidentStatus
  value?: number
  resource?: string
  peak?: number
  threshold?: number
}
export interface EventFilters {
  monitor?: string
  source?: string
  page: number
  limit: number
  server?: string
  status?: string
  severity?: string
  type?: string
  from?: number
  until?: number
  q?: string
  types?: string
  id?: string
}
export interface Availability {
  percent: number | null
  days: { start: number; down: number; value: number | null }[]
}
export interface Diagnostics {
  version: string
  agentVersion: string
  uptime: number
  databaseBytes: number
  walBytes: number
  backupBytes: number
  registered: number
  active: number
  unavailable: number
  reports: number
  errors: number
  lastBackup: number | null
  databaseOk: boolean
  backupOk: boolean
  backupIntervalHours: number
  backupRetentionDays: number
  backupLimit: number
}
export interface Settings {
  overviewHidden: string[]
  thresholds?: Thresholds
  setupProfiles: import('@/services/api/setup').SetupTemplate[]
  title: string
  locale: Locale
  timezone: string
  dateFormat: 'iso' | 'dmy' | 'mdy'
  units: 'bytes' | 'bits'
  interval: number
  theme: Theme
  compact: boolean
  collapsed: boolean
  view: View
  privacy: boolean
  telegram: boolean
  emailAlerts: boolean
  webhook: boolean
  cpu: number
  memory: number
  disk: number
  delay: number
  user: string
  email: string
  twoFactor: boolean
  tokens: string[]
  sessions: string[]
}
export interface Filters {
  query: string
  status: string
  country: string
  tag: string
}
export type SortColumn = 'name' | 'status' | 'city' | 'cpu' | 'memory' | 'disk' | 'rx' | 'tx' | 'uptime'
export interface Sort {
  key: SortColumn
  desc: boolean
}
export interface Row {
  server: Server
  metric: Snapshot
}
