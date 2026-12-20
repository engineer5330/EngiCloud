import type { Incident, Server } from '@/types'
const day = 86400000
type Interval = { serverId: string; started: number; ended?: number }
// The demo retains its own observation intervals independently of the paginated journal.
export function availability(
  events: Incident[],
  servers: Server[],
  now: number,
  count = 30,
  maintenance: Interval[] = [],
) {
  const failures = events.filter((e) => e.type === 'offline')
  let total = 0,
    lost = 0
  const days = Array.from({ length: count }, (_, i) => {
    const start = now - (count - i) * day,
      end = start + day
    let elapsed = 0,
      down = 0
    for (const s of servers) {
      const from = Math.max(start, s.since)
      if (from >= end) continue
      const overlaps = (v: Interval) => v.serverId === s.id && v.started < end && (v.ended ?? now) > from
      const planned = maintenance.filter(overlaps),
        missing = failures.filter(overlaps)
      const bounds = [
        from,
        end,
        ...[...planned, ...missing].flatMap((v) => [
          Math.max(from, v.started),
          Math.min(end, v.ended ?? now),
        ]),
      ].sort((a, b) => a - b)
      for (let j = 1; j < bounds.length; j++) {
        const at = bounds[j - 1],
          span = bounds[j] - at
        const covers = (v: Interval) => v.started <= at && at < (v.ended ?? now)
        if (planned.some(covers)) continue
        elapsed += span
        if (missing.some(covers)) down += span
      }
    }
    total += elapsed
    lost += down
    return { start, down, value: elapsed ? (1 - down / elapsed) * 100 : null }
  })
  return { days, percent: total ? (1 - lost / total) * 100 : null }
}
