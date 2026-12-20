import type { Range, Sample, Series, Server, Snapshot, Traffic } from '@/types'
import { hardware } from './hardware'
import { sample, volume } from './simulator'
import { boundaries } from './periods'

function detail(s: Server, p: Sample, traffic: Traffic) {
  const hw = hardware(s, p)
  const ramUsed = (s.ram * p.memory) / 100
  const ramAvailable = s.ram - ramUsed
  const swapUsed = (hw.system.swap * p.swap) / 100
  const tcpEstablished = hw.interfaces.reduce((sum, i) => sum + i.connections, 0)
  const tcpTimeWait = Math.round(2 * p.tx)
  const extra: Record<string, number> = {
    cpuUser: p.cpu * 0.72,
    cpuSystem: p.cpu * 0.2,
    cpuIoWait: p.cpu * 0.06,
    cpuSteal: p.cpu * 0.02,
    cpuIdle: 100 - p.cpu,
    ramTotal: s.ram,
    ramUsed,
    ramAvailable,
    ramFree: ramAvailable * 0.46,
    ramCached: ramAvailable * 0.49,
    ramBuffers: ramAvailable * 0.05,
    swapTotal: hw.system.swap,
    swapUsed,
    swapFree: hw.system.swap - swapUsed,
    swapIn: p.read * 0.012,
    swapOut: p.write * 0.018,
    load1: p.load,
    load5: p.load * 0.78 + s.cores * 0.06,
    load15: p.load * 0.51 + s.cores * 0.12,
    tcpTotal: tcpEstablished + tcpTimeWait + 6,
    tcpEstablished,
    tcpListen: 6,
    tcpTimeWait,
    tcpCloseWait: 0,
    tcpSynSent: 0,
    tcpSynReceived: 0,
    psiCpu: Math.max(0, p.cpu - 42) * 0.45,
    psiMemory: p.memory * 0.012,
    psiIo: p.write * 0.8,
    oom: 0,
  }
  const drives = hw.drives.map((d, i) => {
    const inodesTotal = Math.round(d.capacity * 62000)
    const inodesUsed = Math.round((inodesTotal * p.disk) / (i ? 180 : 130))
    return { ...d, inodesTotal, inodesUsed, inodesFree: inodesTotal - inodesUsed, ioAvailable: true }
  })
  const interfaces = hw.interfaces.map((n, i) => {
    const loopback = n.name === 'lo'
    return {
      ...n,
      counted: !loopback,
      ifIndex: i + 1,
      rx: loopback ? p.rx / 40 : p.rx,
      tx: loopback ? p.rx / 40 : p.tx,
      rxBytes: Math.round((loopback ? traffic.rx / 40 : traffic.rx) * 1e6),
      txBytes: Math.round((loopback ? traffic.rx / 40 : traffic.tx) * 1e6),
      dropped: 0,
    }
  })
  return { extra, drives, interfaces }
}

// Demo server records are replaced on edit. Reuse their counters between ticks.
const counters = new WeakMap<Server, Traffic & { time: number }>()
export function detailedSnapshot(s: Server, current: Snapshot): Snapshot {
  const previous = counters.get(s)
  const base = previous && previous.time <= current.time ? previous : { time: s.boot, rx: 0, tx: 0 }
  const delta = volume(s, base.time, current.time)
  const traffic = { time: current.time, rx: base.rx + delta.rx, tx: base.tx + delta.tx }
  counters.set(s, traffic)
  return { ...current, ...detail(s, current, traffic) }
}

function normalized(s: Server, p: Sample, traffic: Traffic) {
  const { drives, interfaces, extra } = detail(s, p, traffic)
  for (const d of drives) {
    const key = 'drive:' + d.mount + ':'
    extra[key + 'free'] = d.capacity - d.used
    extra[key + 'percent'] = (100 * d.used) / d.capacity
    extra[key + 'inodesPercent'] = (100 * d.inodesUsed) / d.inodesTotal
    for (const name of [
      'used',
      'read',
      'write',
      'iops',
      'inodesTotal',
      'inodesUsed',
      'inodesFree',
    ] as const)
      extra[key + name] = d[name]
  }
  for (const n of interfaces) {
    for (const name of ['rx', 'tx', 'rxBytes', 'txBytes', 'errors', 'dropped'] as const)
      extra['net:' + n.name + ':' + name] = n[name]
  }
  return extra
}

export function detailedSeries(s: Server, points: Sample[], range: Range): Series {
  const step = points.length > 1 ? points[1].time - points[0].time : undefined
  const stats: NonNullable<Series['stats']> = {}
  let cursor = s.since
  let traffic = { rx: 0, tx: 0 }
  const samples = points.map((p, i) => {
    if (cursor < s.boot && p.time >= s.boot) {
      cursor = s.boot
      traffic = { rx: 0, tx: 0 }
    }
    const amount = volume(s, cursor, p.time)
    traffic.rx += amount.rx
    traffic.tx += amount.tx
    cursor = p.time
    const extra = normalized(s, p, traffic)
    const min: Record<string, number> = {},
      max: Record<string, number> = {}
    // Compare with an original reading in the simulator's averaged window.
    const raw = range !== 'live' && step && i && i < points.length - 1 ? sample(s, p.time - step / 2) : p
    const values = { ...raw, ...(raw === p ? extra : normalized(s, raw, traffic)) }
    for (const [key, value] of Object.entries({ ...p, ...extra })) {
      if (typeof value !== 'number' || key === 'time') continue
      const original = values[key as keyof typeof values]
      if (typeof original !== 'number') continue
      min[key] = Math.min(value, original)
      max[key] = Math.max(value, original)
      const stat = (stats[key] ??= { min: Infinity, max: -Infinity, avg: 0 })
      stat.avg += value / points.length
      stat.min = Math.min(stat.min, min[key])
      stat.max = Math.max(stat.max, max[key])
    }
    return { ...p, extra, min, max }
  })
  return { id: s.id, points: samples, stats, step }
}

export function dailyTraffic(s: Server, now: number, zone: string) {
  const days = []
  let until = now
  for (let i = 0; i < 30; i++) {
    const { today: time } = boundaries(i ? until - 1 : until, zone, 1)
    if (until < s.since) break
    days.push({ time, ...volume(s, time, until) })
    until = time
  }
  return days.reverse()
}
