import { number } from '@/utils/format'
import type { Key, Translate } from '@/locales'
import type { Incident, IncidentStatus, Severity, EventType } from '@/types'
export const events: Record<EventType, Key> = {
  swap: 'High swap usage',
  load: 'High load per core',
  ioWait: 'High I/O wait',
  steal: 'High CPU steal',
  forecast: 'Projected traffic overage',
  backup: 'Backup failure',
  setup: 'VPS setup failed',
  delivery: 'Delivery failed',
  monitorDown: 'Monitor down',
  http: 'HTTP error',
  dns: 'DNS error',
  tls: 'TLS error',
  tcp: 'TCP port unavailable',
  slow: 'Slow response',
  certificate: 'Certificate warning',
  heartbeat: 'Missing heartbeat',
  serviceStopped: 'Service stopped',
  serviceFailed: 'Service failed',
  serviceRestart: 'Service restarted',
  serviceFrequent: 'Frequent restarts',
  serviceAutostart: 'Autostart disabled',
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
  ...events,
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

export const sources: Record<string, Key> = {
  server: 'Server',
  monitor: 'Monitor',
  service: 'Systemd service',
  certificate: 'SSL certificate',
  heartbeat: 'Heartbeat',
  core: 'Core',
  backup: 'Backup',
  delivery: 'Delivery',
}
export function valueUnit(type: EventType, t: Translate) {
  if (
    [
      'load',
      'swap',
      'ioWait',
      'steal',
      'forecast',
      'memory',
      'cpu',
      'disk',
      'inodes',
      'traffic',
      'pressure',
    ].includes(type)
  )
    return '%'
  if (type === 'slow') return ' ' + t('ms')
  if (type === 'certificate') return ' ' + t('d')
  return ''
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
      : ' · ' + number(event.value) + valueUnit(event.type, t)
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
