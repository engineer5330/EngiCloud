import { panelVersion } from '../version'
import type { Server, Sample } from '@/types'

export function hardware(s: Server, sample: Sample) {
  const root = Math.min(80, s.disk * 0.35)
  const used = (s.disk * sample.disk) / 100
  function drive(
    name: string,
    mount: string,
    fs: string,
    capacity: number,
    taken: number,
    weight: number,
  ) {
    const read = weight * sample.read,
      write = weight * sample.write
    return {
      name,
      mount,
      fs,
      capacity,
      used: taken,
      read,
      write,
      iops: Math.round((read + write) * 62.5),
    }
  }
  return {
    system: {
      hostname: s.name.toLowerCase().replace(/\s+/g, '-'),
      kernel: s.os.startsWith('Debian') ? '6.1.0-29' : '6.8.0-51',
      virtualization: 'KVM',
      swap: Math.min(8, s.ram / 4),
      agent: (s.seed === 5 ? '0.2.0' : panelVersion) + '-demo',
      zone: 'UTC',
    },
    interfaces: [
      { name: 'eth0', ip: s.ip, connections: Math.round(48 + sample.rx * 61), errors: 0 },
      { name: 'lo', ip: '127.0.0.1', connections: 8 + (s.seed ?? 0), errors: 0 },
    ],
    drives: [
      drive('vda1', '/', 'ext4', root, (used * root) / s.disk, 0.35),
      drive('vdb1', '/data', 'xfs', s.disk - root, used * (1 - root / s.disk), 0.65),
    ],
  }
}
