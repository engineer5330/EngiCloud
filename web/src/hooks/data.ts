import { useEffect } from 'react'
import { QueryClient, useQuery } from '@tanstack/react-query'
import { services as api, isLive } from '@/services/api'
import type { Range, Row } from '@/types'
import { useSetting } from '@/stores/preferences'
import { running } from '@/services/api/setup'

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
export const useSetup = (server?: string, enabled = true) =>
  useQuery({
    queryKey: ['setup', server],
    queryFn: () => api.setup.list(server),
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
      ? { type: 'active', predicate: (query) => query.queryKey[0] !== 'setup' }
      : { queryKey: ['metrics'] },
  )
export function useStream() {
  const interval = useSetting('interval')
  const zone = useSetting('timezone')
  // The in-browser demo advances pending jobs even after the report closes.
  // In API mode the worker owns the job. Poll its history independently so
  // high-frequency metrics never refetch the entire list on every tick.
  const setup = useSetup(undefined, !isLive)
  // Show a newly enrolled node as soon as its report links to it, even
  // when the user selected a long monitoring refresh interval.
  const registered = setup.data?.jobs
    .filter((j) => j.plan.serverId && j.plan.steps.includes('agent'))
    .map((j) => j.plan.serverId)
    .join(',')
  useEffect(() => {
    if (!registered) return
    for (const key of ['metrics', 'servers', 'events'])
      void client.invalidateQueries({ queryKey: [key] })
  }, [registered])
  useEffect(() => api.metrics.subscribe(interval, tick), [interval, zone])
}
