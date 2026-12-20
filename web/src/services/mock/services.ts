import type { Service, ServiceConfig, UnitApi } from '../api/services'
import type { ServiceHistory } from '../api/services'
import { day } from './seed'

export function unitSimulation(now: number, offline: (id: string) => boolean) {
  const selected = new Map<string, ServiceConfig[]>()
  function get(id: string): Service[] {
    const list =
      selected.get(id) ??
      (['de-01', 'nl-01'].includes(id)
        ? ['nginx', 'docker', 'engicloud-agent'].map((name) => ({
            unit: name + '.service',
            expectEnabled: true,
          }))
        : [])
    return list.map((config) => {
      const failed = id === 'de-01' && config.unit === 'nginx.service'
      const missing = offline(id)
      return {
        ...config,
        description: null,
        activeState: missing ? 'unknown' : failed ? 'failed' : 'active',
        subState: missing ? null : failed ? 'failed' : 'running',
        enabled: missing ? null : true,
        startedAt: missing || failed ? null : now - day,
        uptimeMs: missing || failed ? null : day,
        restarts: failed ? 2 : 0,
        exitCode: failed ? 1 : null,
        ramBytes: missing || failed ? null : 16400000,
        cpuPercent: missing || failed ? null : 0.7,
        updatedAt: missing ? null : now,
        reason: missing ? 'offline' : null,
      }
    })
  }
  const api: UnitApi = {
    async list(id) {
      return { services: get(id), capable: true }
    },
    async update(id, config) {
      selected.set(id, config)
    },
    async history(id, unit) {
      const s = get(id).find((x) => x.unit === unit)
      if (!s || offline(id)) return { windows: [], items: [], total: 0 }
      const downMs = s.activeState === 'failed' ? 3600000 : 0
      const windows: ServiceHistory['windows'] = ([1, 7, 30] as const).map((days) => ({
        days,
        uptimeMs: days * day - downMs,
        downMs,
        failures: downMs ? 1 : 0,
        restarts: s.restarts,
        availability: 100 * (1 - downMs / (days * day)),
      }))
      const items: ServiceHistory['items'] = [
        {
          start: now - 30 * day,
          end: now - downMs,
          activeState: 'active',
          restarts: 0,
          excluded: false,
        },
      ]
      if (downMs)
        items.unshift({
          start: now - downMs,
          end: now,
          activeState: 'failed',
          restarts: 2,
          excluded: false,
        })
      return { windows, items, total: items.length }
    },
  }
  function summary(id: string) {
    const rows = get(id)
    return {
      total: rows.length,
      active: rows.filter((s) => s.activeState === 'active').length,
      failed: rows.filter((s) => s.activeState === 'failed').length,
      unknown: rows.filter((s) => s.activeState === 'unknown').length,
    }
  }
  return { api, summary }
}
