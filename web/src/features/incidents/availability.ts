import type { Incident, Server } from '@/types'
const day = 86400000
export function availability(events: Incident[], servers: Server[], now: number) {
  const failures = events.filter((e) => e.type === 'offline')
  let total = 0,
    lost = 0
  const days = Array.from({ length: 30 }, (_, i) => {
    const start = now - (30 - i) * day,
      end = start + day
    let elapsed = 0,
      down = 0
    for (const s of servers) {
      const from = Math.max(start, s.since)
      elapsed += Math.max(0, end - from)
      for (const e of failures) {
        if (e.serverId === s.id)
          down += Math.max(0, Math.min(e.ended ?? now, end) - Math.max(e.started, from))
      }
    }
    total += elapsed
    lost += down
    return { start, down, value: elapsed ? (1 - down / elapsed) * 100 : null }
  })
  return { days, percent: total ? (1 - lost / total) * 100 : null }
}
