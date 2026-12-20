import type { SiteUpdateService } from './siteUpdate'
import type { MonitorApi } from './monitors'
import type { UnitApi } from './services'
import type { MaintenanceApi } from './maintenance'
import type { NotificationApi } from './notifications'
export type Request = <T = void>(path: string, method?: string, data?: unknown) => Promise<T>
import type { SetupService } from './setup'
import type {
  Incident,
  IncidentStats,
  TimelineEntry,
  Availability,
  EventFilters,
  Diagnostics,
  Range,
  Series,
  Server,
  ServerConfig,
  ServerInfo,
  Settings,
  Snapshot,
  TrafficReport,
} from '@/types'

export interface Enrollment {
  id: string
  token: string
  expiresAt: number
  sha256: string
}
export interface ServerService {
  invite?(info: ServerInfo): Promise<Enrollment>
  list(): Promise<Server[]>
  create(info: ServerInfo): Promise<Server>
  update(id: string, config: ServerConfig): Promise<Server>
  remove(id: string): Promise<void>
}
export type Connection = 'Connected' | 'Reconnecting' | 'Connection lost' | 'Stale data'
export interface MetricsService {
  refresh(): Promise<void>
  current(): Promise<Snapshot[]>
  diagnostics(): Promise<Diagnostics>
  history(range: Range, id?: string, end?: number, resource?: string): Promise<Series[]>
  traffic(id: string): Promise<TrafficReport>
  subscribe(
    interval: number,
    onUpdate: () => void,
    onStatus?: (value: Connection) => void,
    onChange?: (topic: string, id: string) => void,
  ): () => void
}
export interface IncidentService {
  page(filters: EventFilters): Promise<{ items: Incident[]; total: number }>
  availability(id?: string, days?: number): Promise<Availability>
  list(): Promise<Incident[]>
  stats(): Promise<IncidentStats>
  timeline(id: string): Promise<TimelineEntry[]>
  comment(id: string, comment: string): Promise<void>
  acknowledge(id: string): Promise<void>
}
export interface SettingsService {
  load(): Promise<Settings>
  save(data: Settings): Promise<void>
}
export interface AuthService {
  authenticated(): boolean
  setupRequired?(): boolean
  available?(): boolean
  login(email: string, password: string, code?: string): Promise<void>
  logout(): void | Promise<void>
  changePassword(password: string, currentPassword: string): Promise<void>
}
export interface Services {
  siteUpdate: SiteUpdateService
  notifications: NotificationApi
  monitors: MonitorApi
  units: UnitApi
  maintenance: MaintenanceApi
  setup: SetupService
  servers: ServerService
  metrics: MetricsService
  incidents: IncidentService
  settings: SettingsService
  auth: AuthService
}
