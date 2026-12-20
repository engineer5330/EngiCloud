import { expect, it, vi, afterEach } from 'vitest'
import { createMock } from '@/services/mock'
import { translate } from '@/locales'
import { elapsedText, setupDefaults, standard, stepElapsed } from './model'

afterEach(() => vi.useRealTimers())
it('tracks each step, including failed verification, without restoring approvals on retry', async () => {
  vi.useFakeTimers()
  const { setup } = createMock()
  const target = { ip: '203.0.113.113', port: 22, user: 'ubuntu' }
  const challenge = await setup.key(target, 'demo-input')
  const plan = await setup.preview({
    ...challenge,
    info: { name: 'Demo', country: 'GB', city: 'London', description: '', tags: [], provider: '' },
    replaceKey: false,
    profile: { ...standard, disableRoot: true },
    access: { method: 'key', secret: 'demo-key', sudoPassword: 'demo-input' },
  })
  const running = await setup.apply(plan.id)
  expect(stepElapsed(running, 'check', running.started + 280)).toBe(280)
  expect(stepElapsed(running, 'finish', running.started + 280)).toBeUndefined()
  vi.advanceTimersByTime(30000)
  const job = (await setup.list()).jobs[0]
  expect(job).toMatchObject({
    status: 'failed',
    problem: 'unknown',
    cause: 'access',
    current: 'verify',
    rebootRequired: true,
  })
  for (const step of [...job.completed, job.current])
    expect(stepElapsed(job, step, Date.now())).toBe(600)
  expect(stepElapsed({ ...job, durations: undefined }, job.current, Date.now())).toBeUndefined()
  expect(job.updated - job.started).toBe((plan.steps.indexOf('verify') + 3) * 600)
  const retry = setupDefaults(job)
  expect(retry).toMatchObject({
    target,
    unconfirmed: true,
    profile: { disableRoot: false, disablePassword: false },
  })
  expect(JSON.stringify(retry)).not.toMatch(/fingerprint|demo-input|demo-key|demo-\d+|confirmReplace/)
  await expect(setup.apply(plan.id)).rejects.toThrow('expired')
})
it('localizes elapsed time, including sub-second stages', () => {
  expect(elapsedText(600, translate('ru'))).toBe('600 мс')
  expect(elapsedText(3723000, translate('en'))).toBe('1h 2m 3s')
})
