import type { Quota, TrafficReport } from '@/types'
import { total } from './metrics'

export function projection(report: TrafficReport, quota: Quota, now: number, since = report.from) {
  const used = total(report.period, quota.direction)
  const limit = quota.gb * 1000
  const percent = (used / limit) * 100
  const remaining = Math.max(0, limit - used)
  const start = Math.max(report.from, since)
  const elapsed = Math.min(now, report.until) - start
  const rate = elapsed > 0 ? used / elapsed : undefined
  const estimate = rate === undefined ? undefined : rate * (report.until - start)
  const perDay = rate === undefined ? undefined : rate * 86400000
  const dailyBudget = now < report.until ? (remaining * 86400000) / (report.until - now) : undefined
  const reachesAt = rate && remaining > 0 ? start + limit / rate : undefined
  const exhaustedAt = reachesAt && reachesAt < report.until ? reachesAt : undefined
  return { used, percent, remaining, estimate, perDay, dailyBudget, exhaustedAt }
}
