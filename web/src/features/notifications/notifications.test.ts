import { afterEach, describe, expect, it, vi } from 'vitest'
import { notificationApi, type ChannelInput } from '@/services/api/notifications'
import { mockNotifications } from '@/services/mock/notifications'
import { seedEvents } from '@/services/mock/seed'
import { newRule, people, reminders } from './ruleValues'

const input: ChannelInput = {
  kind: 'webhook',
  enabled: true,
  name: 'Example',
  locale: 'en',
  events: [],
  severities: [],
  retries: 3,
  timeoutMs: 1000,
}
const secret = () => crypto.randomUUID()
afterEach(() => {
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

describe('notification API', () => {
  it('uses distinct read, retry and owner-authorized routes with no credentials in paths', async () => {
    const calls: { path: string; method: string; body: unknown }[] = []
    const api = notificationApi(async <T>(path: string, method = 'GET', body?: unknown) => {
      calls.push({ path, method, body })
      return undefined as T
    })
    const currentPassword = secret(),
      token = secret(),
      url = 'https://example.org/' + secret()
    await api.saveChannel({ ...input, currentPassword, secret: token, url })
    await api.saveChannel({ ...input, currentPassword }, 'h/1')
    await api.verify('bot', currentPassword)
    await api.code('bot', currentPassword)
    await api.recipient('bot', 'new/1', {
      approved: true,
      events: [],
      severities: [],
      locale: 'ru',
      mutedUntil: 1,
      currentPassword,
    })
    await api.removeChannel('h/1', currentPassword)
    await api.test('bot')
    await api.read(['13'])
    await api.read()
    await api.retry('job/42')
    expect(calls.map((c) => c.method + ' ' + c.path)).toEqual([
      'POST /notifications/channels',
      'PUT /notifications/channels/h%2F1',
      'POST /notifications/channels/bot/verify',
      'POST /notifications/channels/bot/code',
      'PUT /notifications/channels/bot/recipients/new%2F1',
      'DELETE /notifications/channels/h%2F1',
      'POST /notifications/channels/bot/test',
      'PUT /notifications/read',
      'PUT /notifications/read',
      'POST /notifications/deliveries/job%2F42/retry',
    ])
    expect(
      calls
        .slice(0, 6)
        .every((c) => (c.body as { currentPassword: string }).currentPassword === currentPassword),
    ).toBe(true)
    expect(Object.keys(calls[1].body as object)).not.toContain('secret')
    expect(Object.keys(calls[1].body as object)).not.toContain('url')
    expect(calls[7].body).toEqual({ ids: ['13'] })
    expect(calls[8].body).toEqual({})
  })
  it('encodes inbox search and delivery filters independently', async () => {
    const requests: string[] = []
    const api = notificationApi(async <T>(path: string) => {
      requests.push(path)
      return undefined as T
    })
    await api.inbox('unread', 'проверка &filter=all', 2)
    await api.history('a&b', 'retrying', 3)
    const queries = requests.map((path) =>
      Object.fromEntries(new URL(path, 'https://example.org').searchParams),
    )
    expect(queries).toEqual([
      { filter: 'unread', q: 'проверка &filter=all', page: '2', limit: '25' },
      { channel: 'a&b', status: 'retrying', page: '3', limit: '25' },
    ])
  })
})

describe('rule editor', () => {
  it('uses full days and validates distinct reminder times after the delay', () => {
    expect(newRule('Europe/Paris')).toMatchObject({
      days: [],
      start: '00:00',
      end: '00:00',
      timezone: 'Europe/Paris',
    })
    expect(reminders('', 60)).toEqual([])
    expect(reminders('900, 1800, 604800', 60)).toEqual([900, 1800, 604800])
    for (const invalid of [
      '60',
      '100,90',
      '99,99',
      '123,',
      '1e3',
      '604801',
      '101,102,103,104,105,106,107,108,109',
    ])
      expect(reminders(invalid, 60)).toBeNull()
  })
  it('filters by selected channels and approved chats, and masks recipient labels', async () => {
    const api = mockNotifications(undefined, undefined, undefined, () => true)
    await api.code('bot', '')
    const rows = await api.channels()
    expect(people(rows, ['bot'], false)).toEqual([['duty', 'Telegram · On-call']])
    expect(people(rows, ['mail', 'bot'], true).map(([, label]) => label)).toEqual([
      'Telegram · ••• 1',
      'Operations · ••• 1',
    ])
    const pending = rows[0].recipients.find((r) => !r.approved)!
    const grant = {
      currentPassword: secret(),
      approved: true,
      locale: 'ru' as const,
      severities: ['critical'],
      events: ['cpu'],
      mutedUntil: 0,
    }
    await api.recipient('bot', pending.id, grant)
    expect(people(await api.channels(), ['bot'], false)).toHaveLength(2)
    expect(JSON.stringify(await api.channels()).includes(grant.currentPassword)).toBe(false)
    await api.recipient('bot', pending.id, { ...grant, approved: false })
    expect(people(await api.channels(), ['bot'], false)).toHaveLength(1)
  })
})

describe('offline notifications', () => {
  it('marks individual and paginated notices read without acknowledging the incident', async () => {
    const incidents = seedEvents(Date.now())
    const api = mockNotifications(() => incidents)
    const [issue] = (await api.inbox('critical', 'gateway', 1)).items
    expect(issue.read).toBe(false)
    await api.read([issue.id])
    expect((await api.inbox('unread', 'gateway', 1)).total).toBe(0)
    expect(incidents.find((e) => e.id === issue.incidentId)?.status).toBe('active')
    expect((await api.inbox('all', '', 2)).items.length).toBeGreaterThan(0)
    await api.read()
    expect((await api.inbox('unread', '', 1)).total).toBe(0)
    expect((await api.inbox('resolved', '503', 1)).items[0].phase).toBe('resolved')
  })
  it('discards secrets and never sends data off-device', async () => {
    const fetch = vi.fn()
    vi.stubGlobal('fetch', fetch)
    const api = mockNotifications()
    const currentPassword = secret(),
      url = 'https://example.org/' + secret(),
      signing = secret()
    const { id } = await api.saveChannel({ ...input, currentPassword, url, secret: signing })
    await api.test(id)
    const stored = JSON.stringify([await api.channels(), await api.history(id, '', 1)])
    expect([url, signing, currentPassword].some((v) => stored.includes(v))).toBe(false)
    expect(fetch).not.toHaveBeenCalled()
    await api.removeChannel(id, '')
    expect((await api.history(id, 'cancelled', 1)).total).toBe(1)
  })
  it('limits retries to failed deliveries and moves them to delivered once', async () => {
    vi.useFakeTimers()
    const api = mockNotifications()
    const [failed] = (await api.history('hook', 'failed', 1)).items
    await api.retry(failed.id)
    await expect(api.retry(failed.id)).rejects.toThrow('409')
    expect((await api.history('hook', 'retrying', 1)).total).toBe(1)
    vi.advanceTimersByTime(2001)
    const [item] = (await api.history('hook', 'delivered', 1)).items
    expect(item.attempts).toBe(failed.attempts + 1)
    expect((await api.history('hook', 'delivered', 1)).items).toEqual([item])
  })
  it('round-trips rules, quiet hours and report schedules, and previews only selected metrics', async () => {
    const api = mockNotifications(undefined, undefined, () => 'ru')
    const { id } = await api.saveRule({ ...newRule('UTC'), name: 'Only Ops', channels: ['mail'] })
    expect(await api.ruleOptions()).toContainEqual({ id, name: 'Only Ops' })
    await api.removeRule(id)
    expect((await api.rules()).some((rule) => rule.id === id)).toBe(false)
    const quiet = { ...(await api.quiet()), enabled: true, days: [1, 7] }
    await api.saveQuiet(quiet)
    expect(await api.quiet()).toEqual(quiet)
    const [daily, weekly] = await api.reports()
    const changed = { ...weekly, enabled: true, metrics: ['availability'] }
    await api.saveReport(changed)
    expect(await api.reports()).toEqual([daily, changed])
    const { text } = await api.preview(changed)
    expect(text).toContain('Доступность')
    expect(text).not.toContain('Трафик')
  })
})
