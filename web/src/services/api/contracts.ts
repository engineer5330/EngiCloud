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

export interface ServerService {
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
  login(email: string, password: string): Promise<void>
  logout(): void
  changePassword(password: string): Promise<void>
}
export interface Services {
  servers: ServerService
  metrics: MetricsService
  incidents: IncidentService
  settings: SettingsService
  auth: AuthService
}
