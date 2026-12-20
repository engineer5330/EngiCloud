import { changed } from './monitoring'
import { setConnection } from '@/stores/connection'
import { useEffect } from 'react'
import { client } from './client'
import { useQuery } from '@tanstack/react-query'
import { services as api, isLive } from '@/services/api'
import type { Range, Row } from '@/types'
import { useSetting } from '@/stores/preferences'
import { running, type SetupJob } from '@/services/api/setup'

export { client }
export const useServers = () => useQuery({ queryKey: ['servers'], queryFn: api.servers.list })
export const useIncidents = () => useQuery({ queryKey: ['events'], queryFn: api.incidents.list })
export const useIncidentStats = () =>
  useQuery({ queryKey: ['events', 'stats'], queryFn: api.incidents.stats, throwOnError: false })
export const useMetrics = () =>
  useQuery({ queryKey: ['metrics', 'current'], queryFn: api.metrics.current })
export function useHistory(range: Range, id?: string, enabled = true, end?: number, resource?: string) {
  // The demo supplies all devices in one bounded series.
  const scope = isLive && id ? resource : undefined
  return useQuery({
    queryKey: ['metrics', 'series', range, id, end, scope],
    queryFn: () => api.metrics.history(range, id, end, scope),
    staleTime: scope ? 0 : Infinity,
    enabled,
  })
}
export const useTraffic = (id: string) =>
  useQuery({ queryKey: ['metrics', 'traffic', id], queryFn: () => api.metrics.traffic(id) })
function setupState(jobs: SetupJob[]) {
  return jobs.map(({ plan, status }) => [plan.id, plan.serverId, status].join(':')).join(',')
}
export const useSetup = (server?: string, enabled = true) =>
  useQuery({
    queryKey: ['setup', server],
    queryFn: async ({ client, queryKey }) => {
      const result = await api.setup.list(server)
      const previous = client.getQueryData<typeof result>(queryKey)
      // Refresh badges and alarms on job transitions even at long metric intervals.
      if (setupState(previous?.jobs ?? []) !== setupState(result.jobs)) {
        for (const key of ['metrics', 'servers', 'events'])
          void client.invalidateQueries({ queryKey: [key] })
      }
      return result
    },
    staleTime: 0,
    throwOnError: false,
    enabled,
    refetchInterval: (query) => {
      if (query.state.data?.jobs.some(running)) return isLive ? 4000 : 600
      return isLive ? 30000 : false
    },
  })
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
  client.invalidateQueries(
    isLive
      ? {
          type: 'active',
          predicate: (query) =>
            !['setup', 'diagnostics', 'monitors', 'maintenance', 'notifications'].includes(
              String(query.queryKey[0]),
            ),
        }
      : { predicate: (query) => ['servers', 'metrics', 'events'].includes(String(query.queryKey[0])) },
  )
export function useStream() {
  const interval = useSetting('interval')
  const zone = useSetting('timezone')
  // The in-browser demo advances pending jobs even after the report closes.
  // In API mode the worker owns the job. Poll its history independently so
  // high-frequency metrics never refetch the entire list on every tick.
  useSetup(undefined, !isLive)
  useEffect(() => api.metrics.subscribe(interval, tick, setConnection, changed), [interval, zone])
}
