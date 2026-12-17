import { number } from '@/utils/format'
import type { Key, Translate } from '@/locales'
import type { Incident, IncidentStatus, Severity, EventType } from '@/types'
export const events: Record<EventType, Key> = {
  offline: 'Server offline',
  online: 'Server online',
  cpu: 'High CPU usage',
  memory: 'High memory usage',
  disk: 'Low disk space',
  traffic: 'Traffic limit reached',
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
  offline: 'Server connection lost',
  online: 'Server connection established',
  cpu: 'CPU utilization reached',
  memory: 'Memory utilization reached',
  disk: 'Disk utilization reached',
  traffic: 'Monthly traffic used',
  reboot: 'Server restarted',
}
export const describe = (event: Incident, t: Translate) =>
  t(descriptions[event.type]) + (event.value ? ' ' + number(event.value) + '%' : '')
