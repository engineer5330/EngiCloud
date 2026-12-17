import { describe, expect, it } from 'vitest'
import { createMock } from './index'
import { seedServers, seedEvents, defaults, day } from './seed'
import { report } from './periods'
import { availability } from '@/features/incidents/availability'
import { shouldNotify } from '@/features/incidents/notifications'
import { projection } from '@/utils/quota'

describe('demo workflows', () => {
  it('publishes a new server, applies maintenance changes and removes dependent data', async () => {
    const { servers, metrics, incidents } = createMock()
    const s = await servers.create({
      name: 'Demo',
      country: 'DE',
      city: 'Berlin',
      tags: ['demo'],
      provider: 'Demo',
      description: '',
      os: 'Debian',
      arch: 'aarch64',
    })
    expect((await metrics.current()).find((m) => m.id === s.id)?.month.rx).toBe(0)
    expect((await metrics.history('30d', s.id))[0].points).toHaveLength(1)
    expect((await servers.update(s.id, { ...s, maintenance: true })).status).toBe('maintenance')
    expect((await incidents.list())[0]).toMatchObject({ serverId: s.id, type: 'online' })
    await servers.remove(s.id)
    expect((await servers.list()).some((v) => v.id === s.id)).toBe(false)
    expect((await incidents.list()).some((v) => v.serverId === s.id)).toBe(false)
    expect(await metrics.current()).toHaveLength(8)
  })
  it('separates acknowledgment, delivery rules and availability', async () => {
    const now = Date.now()
    const { incidents } = createMock()
    const event = (await incidents.list())[0]
    const servers = seedServers(now)
    expect(shouldNotify(event, servers[2], defaults, now)).toBe(true)
    expect(shouldNotify(event, servers[2], { ...defaults, cpu: 99 }, now)).toBe(false)
    expect(shouldNotify(event, servers[2], { ...defaults, delay: 2000 }, now)).toBe(false)
    await incidents.acknowledge(event.id)
    expect((await incidents.list())[0].status).toBe('acknowledged')
    const history = availability(seedEvents(now), [servers[5]], now)
    expect(history.days.at(-1)?.down).toBe(38 * 60000)
    expect(history.percent).toBeCloseTo((1 - (38 * 60000) / (30 * day)) * 100)
  })
  it('forecasts incoming, outgoing and combined traffic from the reset date', () => {
    const time = Date.UTC(2026, 1, 15)
    const s = seedServers(time)[0],
      data = report(s, time, 'UTC')
    const incoming = projection(data, { ...s.quota, direction: 'rx' }, time)
    const outgoing = projection(data, { ...s.quota, direction: 'tx' }, time)
    const combined = projection(data, s.quota, time)
    expect(combined.used).toBeCloseTo(incoming.used + outgoing.used)
    expect(combined.estimate).toBeCloseTo(combined.used * 2)
    expect(combined.percent).toBeCloseTo(combined.used / 100000)
  })
})
