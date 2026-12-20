import { describe, it, expect, vi, afterEach } from 'vitest'
import { createMock } from '@/services/mock'
import { createApi } from '@/services/api/real'
import { filtered, filters, summary, validate } from './model'
import { health } from '../overview/health'
import { validUnit } from '../services/model'
import { instant, isActive, wallTime } from '@/utils/schedule'

describe('monitoring panel', () => {
  afterEach(() => vi.unstubAllGlobals())
  it('searches only unmasked fields, combines filters and weights uptime by observed duration', async () => {
    const rows = await createMock().monitors.list()
    expect(filtered(rows, { ...filters, q: 'api.example.com' }, true)).toHaveLength(0)
    expect(
      filtered(
        rows,
        {
          ...filters,
          q: 'api.example.com',
          type: 'https',
          status: 'down',
          tag: 'production',
          incident: 'yes',
        },
        false,
      ).map((m) => m.id),
    ).toEqual(['gateway'])
    expect(filtered(rows, { ...filters, server: 'de-01' }, false).map((m) => m.id)).toEqual(['website'])
    expect(summary([])).toMatchObject({ percent: null, average: null })
    const sample = (observedMs: number, downMs: number) => ({
      ...rows[0],
      availability: { percent: null, observedMs, downMs, bins: [] },
    })
    expect(summary([sample(90, 0), sample(10, 10), sample(0, 0)]).percent).toBe(90)
  })
  it('distinguishes all six health states and never treats missing data as healthy', async () => {
    const api = createMock()
    const [up, down, slow] = await api.monitors.list()
    const server = (await api.servers.list())[1]
    const now = Date.now(),
      stats = { unresolved: 0, activeCritical: 0 }
    expect(health([server], [up], stats, now, true).condition).toBe('All systems operational')
    expect(health([], [], stats, now, true).condition).toBe('Insufficient data')
    expect(health([server], [up], stats, now, false).condition).toBe('Insufficient data')
    expect(health([server], [up], stats, now + 3600000, true).condition).toBe('Insufficient data')
    expect(health([server], [{ ...up, lastCheck: null }], stats, now, true).condition).toBe(
      'Insufficient data',
    )
    expect(health([server], [{ ...up, status: 'maintenance' }], stats, now, true).condition).toBe(
      'Maintenance',
    )
    expect(health([server], [slow], stats, now, true).condition).toBe('Degraded performance')
    expect(health([server], [up, down], stats, now, true).condition).toBe('Partial outage')
    expect(health([server], [down], stats, now, true).condition).toBe('Major outage')
    expect(
      health(
        [{ ...server, serviceSummary: { active: 0, total: 1, failed: 0, unknown: 1 } }],
        [],
        stats,
        now,
        true,
      ).condition,
    ).toBe('Insufficient data')
  })
  it('rejects credentials, query strings and invalid check settings', async () => {
    const [row] = await createMock().monitors.list()
    expect(validate(row.config)).toBeUndefined()
    for (const address of [
      'http://example.com',
      'https://user@example.com',
      'https://example.com/?param=1',
      'https://example.com/#x',
    ]) {
      expect(validate({ ...row.config, address })).toBeDefined()
    }
    for (const extra of [
      { codes: [] },
      { codes: [700] },
      { slowMs: 20001 },
      { thresholds: [0] },
      { thresholds: [1.5] },
    ]) {
      expect(validate({ ...row.config, ...extra })).toBeDefined()
    }
  })
  it('simulates checks and heartbeat secrets without network access or persistent credentials', async () => {
    const fetch = vi.fn()
    vi.stubGlobal('fetch', fetch)
    const { monitors } = createMock()
    const { id, secret } = await monitors.create((await monitors.get('backup')).config)
    expect(secret).toBeUndefined()
    await monitors.revoke(id, 'demo')
    expect((await monitors.get(id)).hasSecret).toBe(false)
    expect((await monitors.renew(id, 'demo')).secret).toBe('')
    expect((await monitors.get(id)).hasSecret).toBe(true)
    await monitors.check('gateway')
    expect((await monitors.history('gateway', '1h')).items[0]).toMatchObject({
      code: 502,
      status: 'down',
    })
    expect(fetch).not.toHaveBeenCalled()
  })
  it('sends confirmation only in the request body, uses the session and handles empty accepted responses', async () => {
    vi.stubGlobal('sessionStorage', { getItem: () => 'sample-session' })
    const fetch = vi
      .fn<(path: string, options: RequestInit) => Promise<Response>>()
      .mockImplementation(async () => new Response(null, { status: 202 }))
    vi.stubGlobal('fetch', fetch)
    const api = createApi('/api/v1')
    await api.monitors.check('check')
    await api.monitors.revoke('a/b', 'sample-confirmation')
    const [path, options] = fetch.mock.calls[1]
    expect(path).toBe('/api/v1/monitors/a%2Fb/secret')
    expect(options).toMatchObject({
      method: 'DELETE',
      redirect: 'error',
      cache: 'no-store',
      credentials: 'omit',
      headers: { 'X-EngiCloud-Session': 'sample-session' },
    })
    expect(options.body).toBe(JSON.stringify({ currentPassword: 'sample-confirmation' }))
  })
  it('supports service template instances and rejects arguments, paths and invalid unit names', () => {
    for (const unit of ['nginx.service', 'worker@job-1.service', 'redis-server.service'])
      expect(validUnit(unit)).toBe(true)
    for (const unit of [
      '.service',
      'a..b.service',
      '@a.service',
      '../../unit.service',
      'a.timer',
      'x y.service',
      'a;who.service',
      'a@.service',
      'a'.repeat(121) + '.service',
    ])
      expect(validUnit(unit)).toBe(false)
  })
  it('separates incident sources, acknowledgement and owner comments', async () => {
    const { incidents } = createMock()
    const { items } = await incidents.page({ monitor: 'gateway', source: 'monitor', limit: 25, page: 1 })
    expect(items.map((e) => e.id)).toEqual(['20'])
    const initial = await incidents.stats()
    await incidents.comment('20', 'Investigating')
    expect((await incidents.stats()).active).toBe(initial.active)
    await incidents.acknowledge('20')
    expect(await incidents.stats()).toMatchObject({
      active: initial.active - 1,
      unresolved: initial.unresolved,
    })
    expect((await incidents.timeline('20')).map((e) => e.kind)).toEqual(
      expect.arrayContaining(['lastSuccess', 'failure', 'opened', 'comment', 'acknowledged']),
    )
  })
})
describe('maintenance schedules', () => {
  it('uses the selected time zone, rejects DST gaps and resolves repeated hours to the earlier instant', () => {
    const tz = 'Europe/Berlin'
    expect(instant('2026-03-29T02:30', tz)).toBeUndefined()
    expect(instant('2026-10-25T02:30', tz)).toBe(Date.parse('2026-10-25T00:30:00Z'))
    expect(wallTime(Date.parse('2026-01-10T11:15:13Z'), 'Asia/Kathmandu')).toBe('2026-01-10T17:00:13')
  })
  it('maintains local start times, end exclusivity and month-end clamping', async () => {
    const [base] = await createMock().maintenance.list()
    const start = Date.parse('2026-03-28T09:00:00Z')
    const daily = {
      ...base,
      timezone: 'Europe/Berlin',
      start,
      end: start + 3600000,
      repeat: 'daily' as const,
    }
    expect(isActive(daily, start + 23 * 3600000)).toBe(true)
    expect(isActive(daily, start + 24 * 3600000)).toBe(false)
    const jan = Date.parse('2026-01-31T09:00:00Z')
    expect(
      isActive(
        { ...daily, repeat: 'monthly', start: jan, end: jan + 3600000 },
        Date.parse('2026-02-28T09:30:00Z'),
      ),
    ).toBe(true)
  })
})
