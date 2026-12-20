import type { ActiveState, Service } from '@/services/api/services'
import type { Key } from '@/locales'
export const templates = [
  'docker',
  'caddy',
  'nginx',
  'apache2',
  'httpd',
  'ssh',
  'sshd',
  'postgresql',
  'mysql',
  'mariadb',
  'redis',
  'redis-server',
  'engicloud-agent',
  'engicloud-core',
].map((name) => name + '.service')
export function validUnit(name: string) {
  return (
    name.length <= 128 &&
    !name.includes('..') &&
    /^[a-zA-Z0-9_][a-zA-Z0-9_:.-]*(?:@[a-zA-Z0-9_][a-zA-Z0-9_:.-]*)?\.service$/.test(name)
  )
}
export const states: Record<ActiveState, Key> = {
  active: 'Active',
  inactive: 'Inactive',
  failed: 'Failed',
  activating: 'Activating',
  deactivating: 'Deactivating',
  reloading: 'Reloading',
  unknown: 'Unknown',
  notInstalled: 'Not installed',
  unsupported: 'Unsupported',
}
export const issues: Record<NonNullable<Service['reason']>, Key> = {
  permission: 'The agent cannot read this unit. Check systemd permissions.',
  systemd: 'Systemd is unavailable.',
  timeout: 'Systemd did not respond in time.',
  unavailable: 'Service data unavailable.',
  legacy: 'Update the Linux Agent to collect service data.',
  pending: 'Waiting for a new agent report.',
  offline: 'No agent reports',
}
