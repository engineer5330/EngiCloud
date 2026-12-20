import { defaults as common } from '../defaults'
import type { EventType, Incident, Server, Settings, Status } from '@/types'

export const day = 86400000
export const defaults: Settings = {
  ...common,
  thresholds: {
    cpu: { warning: 90, critical: 95, recovery: 85, duration: 0, closeDelay: 0 },
    memory: { warning: 85, critical: 95, recovery: 80, duration: 0, closeDelay: 0 },
    disk: { warning: 90, critical: 95, recovery: 85, duration: 0, closeDelay: 0 },
    inodes: { warning: 90, critical: 95, recovery: 85, duration: 0, closeDelay: 0 },
    pressure: { warning: 20, critical: 50, recovery: 10, duration: 0, closeDelay: 0 },
  },
  locale: 'en',
  user: 'Alex Morgan',
  email: 'alex@example.com',
  emailAlerts: true,
  sessions: ['Firefox · Linux', 'Safari · iOS'],
}
const inventory: [string, string, string, string, string, number, number, number, number, Status][] = [
  ['DE-01', 'Frankfurt', 'Hetzner', 'Ubuntu 24.04 LTS', 'production,web', 8, 32, 480, 42.34, 'online'],
  ['DE-02', 'Berlin', 'IONOS', 'Debian 12', 'production,db', 4, 16, 240, 18.17, 'online'],
  [
    'NL-01',
    'Amsterdam',
    'Leaseweb',
    'Ubuntu 22.04 LTS',
    'production,proxy',
    8,
    32,
    960,
    67.62,
    'warning',
  ],
  ['FI-01', 'Helsinki', 'Hetzner', 'Rocky Linux 9', 'backup', 4, 16, 2048, 103.28, 'online'],
  ['FR-01', 'Paris', 'Scaleway', 'Debian 12', 'staging,web', 2, 8, 160, 12.75, 'online'],
  ['RU-01', 'Moscow', 'Selectel', 'Ubuntu 24.04 LTS', 'edge,proxy', 4, 16, 320, 33.38, 'offline'],
  ['US-01', 'New York', 'DigitalOcean', 'Fedora 42', 'production,api', 8, 32, 640, 56.03, 'online'],
  ['JP-01', 'Tokyo', 'Vultr', 'AlmaLinux 9', 'edge,api', 2, 8, 128, 7.39, 'maintenance'],
]
export const models = ['AMD EPYC 7543P', 'Intel Xeon Gold 6230', 'AMD EPYC 7763', 'Intel Xeon E-2388G']
export function seedServers(now: number): Server[] {
  return inventory.map(([name, city, provider, os, tags, cores, ram, disk, days, status], i) => ({
    id: name.toLowerCase(),
    name,
    country: name.slice(0, 2),
    city,
    provider,
    os,
    tags: tags.split(','),
    description: '',
    cores,
    ram,
    disk,
    status,
    seed: i,
    arch: 'x86_64',
    model: models[i % 4],
    frequency: [2.8, 2.1, 2.45, 3.2][i % 4],
    maintenance: status === 'maintenance',
    notifications: true,
    quota: { gb: i === 2 ? 20000 : 10000, day: 1, direction: 'total' },
    ip: [
      '192.0.2.10',
      '192.0.2.24',
      '198.51.100.12',
      '198.51.100.38',
      '203.0.113.15',
      '203.0.113.42',
      '192.0.2.75',
      '203.0.113.88',
    ][i],
    boot: now - days * day,
    since: now - 100 * day,
    offlineAt: status === 'offline' ? now - 38 * 60000 : undefined,
  }))
}
export function seedEvents(now: number): Incident[] {
  const events: [string, EventType, number, number?, number?][] = [
    ['nl-01', 'cpu', 9, undefined, 94],
    ['ru-01', 'offline', 38],
    ['de-02', 'memory', 128, 16, 91],
    ['fr-01', 'online', 201, 0],
    ['fr-01', 'offline', 207, 6],
    ['us-01', 'disk', 520, 73, 92],
    ['jp-01', 'reboot', 1350, 2],
    ['de-01', 'traffic', 2641, 140, 88],
    ['fi-01', 'cpu', 4028, 12, 93],
    ['de-01', 'online', 7900, 0],
    ['de-01', 'offline', 7913, 13],
    ['nl-01', 'memory', 18702, 28, 89],
  ]
  return events.map(([serverId, type, minutes, duration, value], i) => ({
    id: String(i),
    serverId,
    type,
    started: now - minutes * 60000,
    ended: duration === undefined ? undefined : now - (minutes - duration) * 60000,
    value,
    peak: value,
    severity:
      type === 'offline' ? 'critical' : type === 'online' || type === 'reboot' ? 'info' : 'warning',
    status: duration === undefined ? 'active' : 'resolved',
  }))
}
