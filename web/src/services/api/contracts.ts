import type { SetupService } from './setup'
import type {
  Incident,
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
export interface MetricsService {
  refresh(): Promise<void>
  current(): Promise<Snapshot[]>
  history(range: Range, id?: string): Promise<Series[]>
  traffic(id: string): Promise<TrafficReport>
  subscribe(interval: number, onUpdate: () => void): () => void
}
export interface IncidentService {
  list(): Promise<Incident[]>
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
  setup: SetupService
  servers: ServerService
  metrics: MetricsService
  incidents: IncidentService
  settings: SettingsService
  auth: AuthService
}
