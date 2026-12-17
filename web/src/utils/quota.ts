import type { Quota, TrafficReport } from '@/types'
import { total } from './metrics'
export function projection(report: TrafficReport, quota: Quota, now: number, since = report.from) {
  const used = total(report.period, quota.direction)
  const percent = used / 10 / quota.gb
  const start = Math.max(report.from, since)
  const estimate = (used * (report.until - start)) / Math.max(now - start, 1)
  return { used, percent, estimate }
}
