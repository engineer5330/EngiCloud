import type { Server, TrafficReport } from '@/types'
import { volume } from './simulator'

const clocks = new Map<string, Intl.DateTimeFormat>()
function parts(time: number, timezone: string) {
  let clock = clocks.get(timezone)
  if (!clock) {
    clock = new Intl.DateTimeFormat('en-GB', {
      timeZone: timezone,
      year: 'numeric',
      month: 'numeric',
      day: 'numeric',
      hour: 'numeric',
      minute: 'numeric',
      second: 'numeric',
      hourCycle: 'h23',
    })
    clocks.set(timezone, clock)
  }
  return Object.fromEntries(clock.formatToParts(time).map((p) => [p.type, Number(p.value)]))
}
// Convert calendar boundaries to UTC instants, including DST transitions.
export function boundaries(now: number, zone: string, reset: number) {
  const { year, month, day } = parts(now, zone)
  const midnight = (delta: number, d: number) => {
    const target = Date.UTC(year, month - 1 + delta, d)
    let t = target
    for (let i = 0; i < 3; i++) {
      const p = parts(t, zone)
      const diff = target - Date.UTC(p.year, p.month - 1, p.day, p.hour, p.minute, p.second)
      if (!diff) break
      t += diff
    }
    return t
  }
  const offset = day >= reset ? 0 : -1
  return {
    today: midnight(0, day),
    yesterday: midnight(0, day - 1),
    month: midnight(0, 1),
    lastMonth: midnight(-1, 1),
    from: midnight(offset, reset),
    until: midnight(offset + 1, reset),
  }
}
export function report(s: Server, now: number, zone: string): TrafficReport {
  const { today, yesterday, month, lastMonth, from, until } = boundaries(now, zone, s.quota.day)
  return {
    today: volume(s, today, now),
    yesterday: volume(s, yesterday, today),
    week: volume(s, now - 604800000, now),
    month: volume(s, month, now),
    lastMonth: volume(s, lastMonth, month),
    period: volume(s, from, now),
    from,
    until,
  }
}
