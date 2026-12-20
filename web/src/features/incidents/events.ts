import { number } from '@/utils/format'
import type { Key, Translate } from '@/locales'
import type { Incident, IncidentStatus, Severity, EventType } from '@/types'
export const events: Record<EventType, Key> = {
  inodes: 'Low inode count',
  pressure: 'Resource pressure',
  oom: 'OOM kills',
  offline: 'No agent reports',
  online: 'Agent connected',
  cpu: 'High CPU usage',
  memory: 'High memory usage',
  disk: 'Low disk space',
  traffic: 'Traffic threshold reached',
  reboot: 'Server reboot',
}
export const eventStates: Record<IncidentStatus, Key> = {
  active: 'Active',
  acknowledged: 'Acknowledged',
  resolved: 'Resolved',
}
export const severities: Record<Severity, Key> = {
  info: 'Info',
  warning: 'Warning',
  critical: 'Critical',
}
const descriptions: Record<EventType, Key> = {
  inodes: 'Low inode count',
  pressure: 'Resource pressure',
  oom: 'OOM kills',
  offline: 'No agent reports',
  online: 'Agent reports resumed',
  cpu: 'CPU utilization reached',
  memory: 'Memory utilization reached',
  disk: 'Disk utilization reached',
  traffic: 'Monthly traffic used',
  reboot: 'Server restarted',
}

export function describe(event: Incident, t: Translate) {
  const pressure =
    event.resource === 'psiMemory'
      ? 'Memory pressure'
      : event.resource === 'psiIo'
        ? 'I/O pressure'
        : 'CPU pressure'
  const title = event.type === 'pressure' ? t(pressure) : t(descriptions[event.type])
  const resource = event.resource && event.type !== 'pressure' ? ' · ' + event.resource : ''
  const value =
    event.value == null || event.type === 'offline'
      ? ''
      : ' · ' + number(event.value) + (event.type === 'oom' ? '' : '%')
  return title + resource + value
}
export function reason(event: Incident, t: Translate) {
  if (event.type === 'cpu' || event.type === 'memory' || event.type === 'disk') {
    const label = event.type === 'memory' ? 'RAM' : event.type === 'cpu' ? 'CPU' : 'Disk'
    return (event.resource || t(label)) + ' ' + (event.value == null ? '' : number(event.value) + '%')
  }
  return describe(event, t)
}
export function matchingTypes(q: string, t: Translate) {
  return Object.keys(events)
    .filter((k) =>
      [events[k as EventType], descriptions[k as EventType]].some((label) =>
        t(label).toLowerCase().includes(q),
      ),
    )
    .join(',')
}
