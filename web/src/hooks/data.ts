import { useEffect } from 'react'
import { QueryClient, useQuery } from '@tanstack/react-query'
import { services as api, isLive } from '@/services/api'
import type { Range, Row } from '@/types'
import { useSetting } from '@/stores/preferences'

export const client = new QueryClient({
  defaultOptions: { queries: { staleTime: Infinity, retry: 1, gcTime: 120000, throwOnError: true } },
})
export const useServers = () => useQuery({ queryKey: ['servers'], queryFn: api.servers.list })
export const useIncidents = () => useQuery({ queryKey: ['events'], queryFn: api.incidents.list })
export const useMetrics = () =>
  useQuery({ queryKey: ['metrics', 'current'], queryFn: api.metrics.current })
export function useHistory(range: Range, id?: string, enabled = true) {
  return useQuery({
    queryKey: ['metrics', 'series', range, id],
    queryFn: () => api.metrics.history(range, id),
    enabled,
  })
}
export const useTraffic = (id: string) =>
  useQuery({ queryKey: ['metrics', 'traffic', id], queryFn: () => api.metrics.traffic(id) })
export function useRows() {
  const { data: servers } = useServers()
  const { data: metrics } = useMetrics()
  const rows: Row[] = []
  if (servers && metrics) {
    const index = new Map(metrics.map((m) => [m.id, m]))
    for (const server of servers) {
      const metric = index.get(server.id)
      if (metric) rows.push({ server, metric })
    }
  }
  return { rows, loading: !servers || !metrics }
}
export const refresh = async () => {
  await api.metrics.refresh()
  await client.invalidateQueries()
}
export const tick = () =>
  client.invalidateQueries(isLive ? { type: 'active' } : { queryKey: ['metrics'] })
export function useStream() {
  const interval = useSetting('interval')
  const zone = useSetting('timezone')
  useEffect(() => api.metrics.subscribe(interval, tick), [interval, zone])
}
