import type { Request } from './contracts'
export interface Schedule {
  name: string
  description: string
  start: number
  end: number
  timezone: string
  repeat: 'once' | 'daily' | 'weekly' | 'monthly'
  servers: string[]
  monitors: string[]
  services: string[]
  tags: string[]
  suppress: boolean
  exclude: boolean
}
export interface Maintenance extends Schedule {
  id: string
  active: boolean
}
export function maintenanceApi(request: Request) {
  return {
    list: () => request<Maintenance[]>('/maintenance'),
    save: (input: Schedule, id?: string) =>
      request<{ id: string }>(
        id ? '/maintenance/' + encodeURIComponent(id) : '/maintenance',
        id ? 'PUT' : 'POST',
        input,
      ),
    remove: (id: string) => request('/maintenance/' + encodeURIComponent(id), 'DELETE'),
  }
}
export type MaintenanceApi = ReturnType<typeof maintenanceApi>
