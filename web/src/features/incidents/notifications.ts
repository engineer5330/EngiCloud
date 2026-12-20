import type { Incident, Server, Settings } from '@/types'

export function shouldNotify(
  event: Incident,
  server: Server | undefined,
  settings: Settings,
  now: number,
) {
  if (!event.serverId) return event.status === 'active' && now - event.started >= settings.delay * 1000
  if (
    !server?.notifications ||
    server.maintenance ||
    server.setupMaintenance ||
    event.status !== 'active'
  )
    return false
  if (now - event.started < settings.delay * 1000) return false
  const { type, value } = event
  if (value !== undefined && (type === 'cpu' || type === 'disk' || type === 'memory'))
    return value >= (event.threshold ?? server.thresholds?.[type]?.warning ?? settings[type])
  return true
}
