import { afterEach, expect, it, vi } from 'vitest'
import { createMock } from './index'
import type { SetupService } from '../api/setup'
import { shouldNotify } from '@/features/incidents/notifications'
import { defaults } from './seed'

afterEach(() => vi.useRealTimers())
const dummy = 'disposable-input'
const profile = {
  updates: true,
  docker: true,
  firewall: true,
  rules: [],
  disablePassword: false,
  disableRoot: false,
}
const info = { name: 'VPS', country: 'GB', city: 'London', provider: '', description: '', tags: [] }
async function inspect(setup: SetupService, ip: string) {
  const { id, fingerprint } = await setup.key({ ip, port: 2222, user: 'ubuntu' }, dummy)
  return setup.preview({
    id,
    fingerprint,
    replaceKey: false,
    access: { method: 'password', secret: dummy, sudoPassword: dummy },
    info,
    profile,
  })
}

it('keeps credentials out of the simulated plan, history and server record', async () => {
  vi.useFakeTimers()
  const { setup, servers } = createMock()
  const { id } = await inspect(setup, '198.51.100.101')
  const { id: another } = await inspect(setup, '198.51.100.101')
  await setup.apply(id)
  await expect(setup.apply(id)).rejects.toThrow('expired')
  await expect(setup.apply(another)).rejects.toThrow('busy')
  vi.advanceTimersByTime(6 * 600)
  const registering = (await setup.list()).jobs[0]
  expect(registering.current).toBe('finish')
  expect((await servers.list()).find((s) => s.id === registering.plan.serverId)).toMatchObject({
    status: 'maintenance',
    maintenance: false,
    setupMaintenance: true,
  })
  vi.advanceTimersByTime(10000)
  const job = (await setup.list()).jobs[0]
  expect(job.result).toMatchObject({ release: '22.04', dockerGuard: true, agent: true, sshPort: 2222 })
  expect(JSON.stringify([job, await servers.list()])).not.toContain(dummy)
  expect((await setup.list()).examples?.some((s) => s.ip === '198.51.100.101')).toBe(false)
  expect((await servers.list()).filter((s) => s.name === 'VPS')).toHaveLength(1)
  expect((await servers.list()).find((s) => s.id === registering.plan.serverId)).toMatchObject({
    status: 'online',
    maintenance: false,
    setupMaintenance: false,
  })
  await servers.remove(job.plan.serverId!)
  expect((await setup.list()).jobs).toHaveLength(0)
})
it('limits automatic maintenance to the affected node and preserves its manual setting', async () => {
  vi.useFakeTimers()
  const { setup, servers, incidents } = createMock()
  const node = (await servers.list()).find((s) => s.id === 'nl-01')!
  const event = (await incidents.list()).find((e) => e.serverId === node.id && e.status === 'active')!
  const key = await setup.key({ ip: node.ip, user: 'ubuntu', port: 22 }, dummy)
  const plan = await setup.preview({
    ...key,
    replaceKey: false,
    serverId: node.id,
    profile,
    access: { method: 'password', secret: dummy, sudoPassword: dummy },
  })
  expect((await servers.list()).find((s) => s.id === node.id)?.status).toBe('warning')
  await setup.apply(plan.id)
  const active = (await servers.list()).filter((s) => s.setupMaintenance)
  expect(active.map((s) => s.id)).toEqual([node.id])
  expect(active[0]).toMatchObject({ status: 'maintenance', maintenance: false })
  expect(shouldNotify(event, active[0], defaults, Date.now())).toBe(false)
  expect((await incidents.list()).find((e) => e.id === event.id)?.status).toBe('resolved')
  await servers.update(node.id, { ...active[0], maintenance: true })
  vi.advanceTimersByTime(10000)
  await setup.list()
  expect((await servers.list()).find((s) => s.id === node.id)).toMatchObject({
    status: 'maintenance',
    maintenance: true,
    setupMaintenance: false,
  })
})
it('expires unused plans, cancels abandoned ones and simulates rollback without enrollment', async () => {
  vi.useFakeTimers()
  const { setup, servers } = createMock()
  const ip = '203.0.113.111'
  const first = await inspect(setup, ip)
  await setup.cancel(first.id)
  await expect(setup.apply(first.id)).rejects.toThrow('expired')
  const second = await inspect(setup, ip)
  vi.advanceTimersByTime(180001)
  await expect(setup.apply(second.id)).rejects.toThrow('expired')
  const plan = await inspect(setup, ip)
  await setup.apply(plan.id)
  vi.advanceTimersByTime(plan.steps.indexOf('verify') * 600)
  expect((await setup.list()).jobs[0].status).toBe('restoring')
  vi.advanceTimersByTime(3000)
  expect((await setup.list()).jobs[0].problem).toBe('restored')
  expect((await servers.list()).some((s) => s.name === 'VPS')).toBe(false)
})

async function inspectExternal(setup: SetupService, port = 443) {
  const { id, fingerprint } = await setup.key({ ip: '203.0.113.112', port: 22, user: 'ubuntu' }, dummy)
  return setup.preview({
    id,
    fingerprint,
    replaceKey: false,
    access: { method: 'key', secret: dummy, sudoPassword: '' },
    info,
    profile: { ...profile, rules: [{ port, protocol: 'tcp', source: 'any' }] },
  })
}

it.each(['preserve', 'merge', 'replace'] as const)(
  'applies only the selected %s policy',
  async (mode) => {
    vi.useFakeTimers()
    const { setup } = createMock()
    const plan = await inspectExternal(setup)
    expect(plan.firewallMode).toBe('preserve')
    expect(plan.facts.firewallAudit?.reasons).toEqual(['existingUfw'])
    expect(plan.facts.firewallAudit?.entries).toHaveLength(7)
    // Mutating the browser's preview cannot change the stored approval.
    plan.choices?.find((c) => c.mode === mode)?.rules.splice(0)
    const job = await setup.apply(plan.id, { mode, confirmReplace: mode === 'replace' })
    expect(job.plan.choices).toBeUndefined()
    expect(job.plan.steps.includes('firewall')).toBe(mode !== 'preserve')
    vi.advanceTimersByTime(10_000)
    const result = (await setup.list()).jobs[0].result!
    expect(result.firewallAudit?.entries.some((e) => e.ports === '8080' && e.action === 'deny')).toBe(
      mode !== 'replace',
    )
    expect(result.firewallAudit?.entries.some((e) => e.ports === '443')).toBe(mode !== 'preserve')
    expect(result.firewallAudit?.inherited).toBe(mode === 'merge')
    expect(result.firewallConflict).toBe(mode === 'preserve')
    if (mode === 'preserve') expect(result.firewallAudit).toEqual(plan.facts.firewallAudit)
  },
)

it('blocks conflicting merges and requires fresh explicit replacement approval', async () => {
  const { setup } = createMock()
  const blocked = await inspectExternal(setup, 8080)
  expect(blocked.choices?.find((c) => c.mode === 'merge')).toMatchObject({
    conflicts: [5, 6],
    issues: ['mergeConflict'],
  })
  await expect(setup.apply(blocked.id, { mode: 'merge', confirmReplace: false })).rejects.toThrow(
    'mergeConflict',
  )
  const retry = await inspectExternal(setup)
  await expect(setup.apply(retry.id, { mode: 'replace', confirmReplace: false })).rejects.toThrow(
    'invalid',
  )
  await expect(setup.apply(retry.id, { mode: 'replace', confirmReplace: true })).rejects.toThrow(
    'expired',
  )
  expect((await setup.list()).jobs).toHaveLength(0)
})
