export type Locale = 'en' | 'ru'
export type Theme = 'light' | 'dark' | 'system'
export type View = 'grid' | 'table'
export const statuses = ['online', 'warning', 'offline', 'maintenance'] as const
export type Status = (typeof statuses)[number]
export const ranges = ['live', '1h', '6h', '24h', '7d', '30d'] as const
export type Range = (typeof ranges)[number]
export const eventTypes = ['offline', 'online', 'cpu', 'memory', 'disk', 'traffic', 'reboot'] as const
export type EventType = (typeof eventTypes)[number]
export type Severity = 'critical' | 'warning' | 'info'
export type IncidentStatus = 'active' | 'acknowledged' | 'resolved'
export type Direction = 'rx' | 'tx' | 'total'

export interface Quota {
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
  maintenance: boolean
  notifications: boolean
  quota: Quota
}
export interface Server extends ServerConfig {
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
  interfaces: { name: string; ip: string; connections: number; errors: number }[]
  drives: {
    name: string
    mount: string
    fs: string
    capacity: number
    used: number
    read: number
    write: number
    iops: number
  }[]
  id: string
  uptime: number
  previousCpu: number
  month: Traffic
}
export interface Series {
  id: string
  points: Sample[]
}
export interface TrafficReport {
  today: Traffic
  yesterday: Traffic
  week: Traffic
  month: Traffic
  lastMonth: Traffic
  period: Traffic
  from: number
  until: number
}
export interface Incident {
  id: string
  serverId: string
  type: EventType
  severity: Severity
  started: number
  ended?: number
  status: IncidentStatus
  value?: number
}
export interface Settings {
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
