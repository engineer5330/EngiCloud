import type { Settings } from '@/types'
import type { Translate } from '@/locales'
export const number = (value: number, digits = 1) => Number(value.toFixed(digits)).toString()
export const percent = (n: number) => number(n) + '%'
export const bytes = (mb: number) => scaled(mb, false, false)
export function scale(max: number, bits: boolean, rate = true) {
  const amount = Math.abs(max) * (bits ? 8 : 1)
  const level =
    amount >= 1e6
      ? 2
      : amount >= 1000
        ? 1
        : amount > 0 && amount < 0.001
          ? -2
          : amount > 0 && amount < 1
            ? -1
            : 0
  const unit = ['', bits ? 'k' : 'k', 'M', 'G', 'T'][level + 2] + (bits ? 'b' : 'B') + (rate ? '/s' : '')
  return { factor: (bits ? 8 : 1) / 1000 ** level, unit }
}
export function scaled(mb: number, bits = false, rate = true) {
  const { factor, unit } = scale(mb, bits, rate)
  const n = mb * factor
  return number(n, n < 10 ? 2 : 1) + ' ' + unit
}
export function duration(ms: number, t: Translate) {
  const minutes = Math.floor(ms / 60000),
    hours = Math.floor(minutes / 60),
    days = Math.floor(hours / 24)
  if (days) return days + t('d') + ' ' + (hours % 24) + t('h')
  if (hours) return hours + t('h') + ' ' + (minutes % 60) + t('m')
  if (minutes) return minutes + t('m')
  return Math.max(0, Math.floor(ms / 1000)) + t('s')
}
type DateSettings = Pick<Settings, 'timezone' | 'dateFormat'>
const cache = new Map<string, Intl.DateTimeFormat>()
export function dateTime(
  time: number,
  prefs: DateSettings,
  format: 'time' | 'short' | 'date' | 'both' | 'day' = 'both',
) {
  let clock = cache.get(prefs.timezone)
  if (!clock) {
    clock = new Intl.DateTimeFormat('en-GB', {
      timeZone: prefs.timezone,
      hourCycle: 'h23',
      year: 'numeric',
      month: '2-digit',
      day: '2-digit',
      hour: '2-digit',
      minute: '2-digit',
      second: '2-digit',
    })
    cache.set(prefs.timezone, clock)
  }
  const {
    year: y,
    month: m,
    day: d,
    hour: h,
    minute: min,
    second: s,
  } = Object.fromEntries(clock.formatToParts(time).map((p) => [p.type, p.value]))
  const date = { iso: [y, m, d].join('-'), mdy: [m, d, y].join('/'), dmy: [d, m, y].join('.') }[
    prefs.dateFormat
  ]
  const short = h + ':' + min
  return {
    time: short + ':' + s,
    short,
    date,
    both: date + ' ' + short,
    day: prefs.dateFormat === 'dmy' ? d + '.' + m : m + '/' + d,
  }[format]
}

// Find the first instant of a calendar day in the panel time zone, including
// days with a midnight offset change. The upper bound is exclusive.
export function calendarBoundary(date: string, timezone: string, next = false) {
  if (!date) return undefined
  const target = Date.parse(date + 'T00:00:00Z') + (next ? 86400000 : 0)
  if (!Number.isFinite(target)) return undefined
  const day = new Date(target).toISOString().slice(0, 10)
  let left = target - 86400000,
    right = target + 86400000
  while (left < right) {
    const mid = Math.floor((left + right) / 2)
    if (dateTime(mid, { timezone, dateFormat: 'iso' }, 'date') < day) left = mid + 1
    else right = mid
  }
  return left
}
