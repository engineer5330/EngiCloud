import type { Schedule } from '@/services/api/maintenance'
import { dateTime } from './format'

const day = 86400000
export const zones = Array.from(
  new Set([
    'UTC',
    Intl.DateTimeFormat().resolvedOptions().timeZone,
    ...Intl.supportedValuesOf('timeZone'),
  ]),
)
export function wallTime(at: number, timezone: string) {
  const prefs = { timezone, dateFormat: 'iso' } as const
  return dateTime(at, prefs, 'date') + 'T' + dateTime(at, prefs, 'time')
}
// Probe offsets on both sides of a DST transition. Reject gaps and use the earlier
// instant of repeated hours, matching the Core recurrence policy.
export function instant(input: string, timezone: string) {
  const target = Date.parse(input + 'Z')
  if (!Number.isFinite(target)) return
  const match = new Date(target).toISOString().slice(0, 19)
  for (const probe of [target - day, target, target + day]) {
    const candidate = target + probe - Date.parse(wallTime(probe, timezone) + 'Z')
    if (wallTime(candidate, timezone) === match) return candidate
  }
}
export function isActive(schedule: Schedule, at: number) {
  const { start, end, repeat, timezone } = schedule
  if (at < start) return false
  if (at < end) return true
  if (repeat === 'once') return false
  const first = new Date(wallTime(start, timezone) + 'Z')
  const today = new Date(wallTime(at, timezone) + 'Z')
  const months =
    (today.getUTCFullYear() - first.getUTCFullYear()) * 12 + today.getUTCMonth() - first.getUTCMonth()
  const length = repeat === 'weekly' ? 7 * day : day
  const n = repeat === 'monthly' ? months : Math.floor((+today - +first) / length)
  return [n, n - 1].some((i) => {
    if (i < 1) return false
    const date = new Date(first)
    if (repeat === 'monthly') {
      date.setUTCMonth(first.getUTCMonth() + i + 1, 0)
      date.setUTCDate(Math.min(first.getUTCDate(), date.getUTCDate()))
    } else date.setTime(+date + i * length)
    const time = instant(date.toISOString().slice(0, 19), timezone)
    return time != null && at >= time && at < time + end - start
  })
}
