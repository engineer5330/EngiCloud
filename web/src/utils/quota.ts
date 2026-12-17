import type { Quota, TrafficReport } from '@/types'
import { total } from './metrics'
export function projection(report: TrafficReport, quota: Quota, now: number) {
  const used = total(report.period, quota.direction)
  const percent = used / 10 / quota.gb
  const estimate = (used * (report.until - report.from)) / Math.max(now - report.from, 1)
  return { used, percent, estimate }
}
