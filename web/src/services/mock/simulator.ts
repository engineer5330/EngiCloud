import { hardware } from './hardware'
import type { Range, Sample, Server, Snapshot, Traffic } from '@/types'
import { day } from './seed'

const tick = 5000
const block = 60 * tick
const windows: Record<Range, number> = {
  live: 600000,
  '1h': 3600000,
  '6h': 21600000,
  '24h': day,
  '7d': 7 * day,
  '30d': 30 * day,
}
const profiles = [
  [25, 54, 38, 3.4],
  [43, 74, 61, 2.3],
  [93, 67, 42, 4.2],
  [12, 31, 77, 1.5],
  [30, 47, 34, 1.8],
  [18, 38, 29, 1.2],
  [36, 62, 54, 3.1],
  [8, 23, 21, 0.6],
]
const clamp = (x: number, min = 0, max = 100) => Math.min(max, Math.max(min, x))
function noise(x: number) {
  let n = Math.imul(x ^ (x >>> 16), 0x45d9f3b)
  n = Math.imul(n ^ (n >>> 16), 0x45d9f3b)
  return ((n ^ (n >>> 16)) >>> 0) / 4294967296
}
function wave(x: number) {
  const i = Math.floor(x),
    f = x - i
  return (noise(i) * (1 - f) + noise(i + 1) * f) * 2 - 1
}
function profile(seed: number) {
  return profiles[seed] ?? profiles[seed % 2]
}

// Each five-minute block has sixty correlated rates. Normalize their means so
// full blocks can be integrated exactly without iterating through every tick.
function pattern(seed: number) {
  const values = Array.from({ length: 60 }, (_, i) => {
    const n = i + seed * 127
    const spike = 1.3 * Math.max(0, wave(n / 2.8)) ** 5
    const rx = clamp(1 + 0.43 * wave(n / 6) + 0.28 * wave(n / 2) + 0.19 * wave(n) + spike, 0.28, 2.4)
    const tx = clamp(0.54 * rx + 0.46 + 0.31 * wave(n / 3 + 892) + 0.14 * wave(n + 823), 0.23, 2.2)
    return { rx, tx }
  })
  const avg = values.reduce((p, v) => ({ rx: p.rx + v.rx / 60, tx: p.tx + v.tx / 60 }), { rx: 0, tx: 0 })
  return values.map((v) => ({ rx: v.rx / avg.rx, tx: v.tx / avg.tx }))
}
const patterns = Array.from({ length: 64 }, (_, i) => pattern(i))
function base(seed: number, b: number) {
  const level =
    profile(seed)[3] *
    (1 +
      0.19 * wave(b / 21 + seed) +
      0.25 * wave(b / 5) +
      0.12 * wave(b) +
      0.18 * Math.sin((b * Math.PI) / 144))
  return { rx: level, tx: level * (0.36 + 0.13 * noise(seed) + 0.085 * wave(b / 13 + seed)) }
}
function network(seed: number, time: number) {
  const b = Math.floor(time / block),
    avg = base(seed, b)
  const i = Math.floor(time / tick) % 60
  const shared = patterns[32 + (b % 32)][i],
    local = patterns[(b + seed * 7) % 32][i]
  return {
    rx: avg.rx * (0.75 * shared.rx + 0.25 * local.rx),
    tx: avg.tx * (0.72 * shared.tx + 0.28 * local.tx),
  }
}
export function sample(s: Server, time: number): Sample {
  const [cpu0, ram, disk] = profile(s.seed ?? 0),
    n = Math.floor(time / tick) + (s.seed ?? 0) * 431
  const { rx, tx } = network(s.seed ?? 0, time)
  const pressure =
    6 * wave(n / 9) + 4 * wave(n / 3) + 2 * wave(n) + 19 * Math.max(wave(n / 5 + 1), 0) ** 6
  const cpu = (s.seed ?? 0) === 2 ? clamp(cpu0 + pressure * 0.45, 90, 99) : clamp(cpu0 + pressure, 2, 88)
  const memory = clamp(ram + wave(n / 18) * 3 + pressure * 0.16, 0, 100)
  return {
    time,
    cpu,
    memory,
    rx,
    tx,
    disk: disk + wave(n / 512) * 2,
    read: rx * (0.72 + 0.5 * wave(n / 4)),
    write: tx * (1.5 + 0.6 * wave(n / 8)),
    load: Math.max(0.02, (cpu / 100) * s.cores + 0.16 * wave(n / 6)),
    swap: Math.max(0, ram * 0.12 + 3 * wave(n / 30)),
  }
}

export function volume(s: Server, start: number, end: number): Traffic {
  let cursor = Math.max(start, s.since)
  end = Math.min(end, s.offlineAt ?? end)
  let rx = 0,
    tx = 0
  while (cursor < end) {
    const full = cursor % block === 0 && cursor + block <= end
    const dt = full ? block : Math.min(tick - (cursor % tick), end - cursor)
    const rate = full ? base(s.seed ?? 0, cursor / block) : network(s.seed ?? 0, cursor)
    // Rates are decimal MB/s, counters are decimal MB.
    rx += (rate.rx * dt) / 1000
    tx += (rate.tx * dt) / 1000
    cursor += dt
  }
  return { rx, tx }
}
export function snapshot(s: Server, now: number, month: Traffic): Snapshot {
  const time = s.offlineAt ?? now
  const point = sample(s, time)
  return {
    ...point,
    ...hardware(s, point),
    id: s.id,
    uptime: Math.max(0, time - s.boot),
    previousCpu: sample(s, time - 60000).cpu,
    month,
  }
}
const fields = ['cpu', 'memory', 'disk', 'rx', 'tx', 'read', 'write', 'load', 'swap'] as const
export function history(s: Server, range: Range, now: number): Sample[] {
  const end = Math.min(now, s.offlineAt ?? now)
  const step = windows[range] / 120
  const count = Math.min(8, step / tick)
  const points: Sample[] = []
  for (let i = 120; i >= 0; i--) {
    const time = end - i * step
    if (time < s.since) continue
    const point = sample(s, time)
    if (i && count > 1 && time - step >= s.since) {
      for (let k = 1; k < count; k++) {
        const sub = sample(s, time - (k * step) / count)
        for (const key of fields) point[key] += sub[key]
      }
      for (const key of fields) point[key] /= count
      const total = volume(s, time - step, time)
      point.rx = (total.rx * 1000) / step
      point.tx = (total.tx * 1000) / step
    }
    points.push(point)
  }
  return points
}
