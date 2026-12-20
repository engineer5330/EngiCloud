import { useQuery } from '@tanstack/react-query'
import { services as api } from '@/services/api'
import type { Monitor, MonitorRange } from '@/services/api/monitors'
import { client } from './client'

export const useMonitors = () =>
  useQuery({
    queryKey: ['monitors', 'list'],
    queryFn: api.monitors.list,
    refetchInterval: 60000,
    staleTime: 30000,
    throwOnError: false,
  })
export const useMonitor = (id: string) =>
  useQuery({
    queryKey: ['monitors', id],
    queryFn: () => api.monitors.get(id),
    refetchInterval: 30000,
    staleTime: 5000,
    throwOnError: false,
    retry: false,
  })
export const useMonitorHistory = (id: string, range: MonitorRange, page = 1, enabled = true) =>
  useQuery({
    queryKey: ['monitors', id, 'history', range, page],
    queryFn: () => api.monitors.history(id, range, page),
    enabled,
    refetchInterval: 60000,
    staleTime: 15000,
  })
export const useUnits = (id: string, enabled = true) =>
  useQuery({ queryKey: ['units', id], queryFn: () => api.units.list(id), enabled: !!id && enabled })
export const useWindows = () =>
  useQuery({
    queryKey: ['maintenance'],
    queryFn: api.maintenance.list,
    refetchInterval: 30000,
    staleTime: 10000,
  })

export function changed(topic: string, id: string) {
  if (topic === 'refresh') {
    for (const key of ['monitors', 'notifications', 'maintenance'])
      void client.invalidateQueries({ queryKey: [key] })
    return
  }
  if (topic === 'incidents') {
    void client.invalidateQueries({ queryKey: ['events'] })
    return
  }
  if (topic !== 'monitors' || !id) {
    void client.invalidateQueries({ queryKey: [topic] })
    return
  }
  const key = ['monitors', id]
  const list = ['monitors', 'list']
  const rows = client.getQueryData<Monitor[]>(list)
  void client.invalidateQueries({ queryKey: key, refetchType: 'none' })
  if (!rows || !client.getQueryCache().find({ queryKey: list })?.isActive()) {
    void client.invalidateQueries({ queryKey: list, refetchType: 'none' })
    void client.refetchQueries({ queryKey: key, type: 'active' })
    return
  }
  // Refresh only the changed monitor. Coalesce overlapping requests with the detail query.
  void client.refetchQueries({ queryKey: key, type: 'active', predicate: (q) => q.queryKey.length > 2 })
  void client
    .fetchQuery({ queryKey: key, queryFn: () => api.monitors.get(id), retry: false })
    .then((row) =>
      client.setQueryData<Monitor[]>(
        list,
        (items) =>
          items &&
          (items.some((item) => item.id === id)
            ? items.map((item) => (item.id === id ? row : item))
            : [row, ...items]),
      ),
    )
    .catch((error) => {
      if (error instanceof Error && error.message === '404')
        client.setQueryData<Monitor[]>(list, (items) => items?.filter((item) => item.id !== id))
      else void client.invalidateQueries({ queryKey: list })
    })
}
