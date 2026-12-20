import { describe, it, expect } from 'vitest'
import { connectionStatus } from './connection'
import { calendarBoundary } from '@/utils/format'
import { availability } from '@/features/incidents/availability'
import { seedServers, day } from '../mock/seed'
describe('Core connectivity and time ranges', () => {
  it('distinguishes a failed socket from stale cached REST data', () => {
    expect(connectionStatus(true, true, 5000, 5, false)).toBe('Connected')
    expect(connectionStatus(true, false, 5000, 5, false)).toBe('Reconnecting')
    expect(connectionStatus(true, true, 16000, 5, false)).toBe('Stale data')
    expect(connectionStatus(true, false, 31000, 5, true)).toBe('Connection lost')
    expect(connectionStatus(false, true, 1000, 5, false)).toBe('Connection lost')
    expect(connectionStatus(true, true, 50000, 60, false)).toBe('Connected')
  })
  it('filters by the selected time zone including daylight-saving transitions', () => {
    expect(calendarBoundary('2026-03-29', 'Europe/Berlin')).toBe(Date.UTC(2026, 2, 28, 23))
    expect(calendarBoundary('2026-03-29', 'Europe/Berlin', true)).toBe(Date.UTC(2026, 2, 29, 22))
  })
  it('removes maintenance once even when the missing interval overlaps', () => {
    const now = Date.UTC(2026, 1, 28)
    const s = seedServers(now)[0],
      serverId = s.id
    const result = availability(
      [
        {
          serverId,
          started: now - day / 2,
          status: 'active',
          type: 'offline',
          severity: 'critical',
          id: '1',
        },
      ],
      [s],
      now,
      1,
      [
        { serverId, started: now - day / 4 },
        { serverId, started: now - 2000 },
      ],
    )
    expect(result.percent).toBeCloseTo((100 * 2) / 3)
    expect(result.days[0].down).toBe(day / 4)
  })
})
