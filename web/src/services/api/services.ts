// GET /servers/{id}/services -> Services
// PUT same path body { services: ServiceConfig[] } -> 204. Max 32 unique units.
// Unit length <=128. /^[a-zA-Z0-9_][a-zA-Z0-9_:.-]*(?:@[a-zA-Z0-9_][a-zA-Z0-9_:.-]*)?\.service$/ reject ".."
// GET /servers/{id}/services/history?unit=docker.service&page=1&limit=25 -> ServiceHistory (latest first, 1..100 per page)
// Incident types serviceStopped (inactive, notInstalled), serviceFailed, serviceRestart, serviceFrequent, serviceAutostart. source service, resource unit
export type ActiveState =
  | 'active'
  | 'inactive'
  | 'failed'
  | 'activating'
  | 'deactivating'
  | 'reloading'
  | 'unknown'
  | 'notInstalled'
  | 'unsupported'
export type ServiceConfig = { unit: string; expectEnabled: boolean }
export type Service = ServiceConfig & {
  description: string | null
  activeState: ActiveState
  subState: string | null
  enabled: boolean | null
  startedAt: number | null
  uptimeMs: number | null
  restarts: number // restarts observed last 24h
  exitCode: number | null
  ramBytes: number | null
  cpuPercent: number | null // % of one logical CPU
  updatedAt: number | null
  reason: 'permission' | 'systemd' | 'timeout' | 'unavailable' | 'legacy' | 'pending' | 'offline' | null
}
export type Services = { capable: boolean; services: Service[] }
export type ServiceHistory = {
  windows: {
    days: 1 | 7 | 30
    uptimeMs: number
    downMs: number
    failures: number
    restarts: number
    availability: number | null
  }[] // %
  items: { start: number; end: number; activeState: ActiveState; restarts: number; excluded: boolean }[]
  total: number
}
import type { Request } from './contracts'
const path = (id: string) => '/servers/' + encodeURIComponent(id) + '/services'
export function unitApi(request: Request) {
  return {
    list: (id: string) => request<Services>(path(id)),
    update: (id: string, services: ServiceConfig[]) => request(path(id), 'PUT', { services }),
    history: (id: string, unit: string, page: number) =>
      request<ServiceHistory>(
        path(id) + '/history?' + new URLSearchParams({ unit, page: String(page), limit: '25' }),
      ),
  }
}
export type UnitApi = ReturnType<typeof unitApi>
