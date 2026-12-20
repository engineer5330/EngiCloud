import { ru } from '@/locales/ru'
import type { Incident, Locale, Server } from '@/types'
import type {
  Channel,
  ChannelInput,
  Delivery,
  Notice,
  NotificationApi,
  Quiet,
  Rule,
  Schedule,
} from '../api/notifications'
import { seedEvents, seedServers } from './seed'

const pageOf = <T>(items: T[], page: number) => ({
  items: items.slice((page - 1) * 25, page * 25),
  total: items.length,
})
const channel = (id: string, data: ChannelInput): Channel => ({
  ...data,
  id,
  configured: true,
  bot: data.kind === 'telegram' ? 'EngiCloud Demo · @example_bot' : null,
  errors: 0,
  error: null,
  lastSuccess: null,
  recipients: [],
})

export function mockNotifications(
  events?: () => Incident[],
  servers?: () => Server[],
  locale: () => Locale = () => 'en',
  telegram: () => boolean = () => false,
): NotificationApi {
  const now = Date.now()
  const past = now - 9 * 60000
  const eventsAtStart = events?.() ?? seedEvents(now),
    serversAtStart = servers?.() ?? seedServers(now)
  const incidents = events ?? (() => eventsAtStart)
  const inventory = servers ?? (() => serversAtStart)
  const read = new Set<string>()
  const base: Pick<ChannelInput, 'events' | 'severities' | 'locale' | 'retries' | 'timeoutMs'> = {
    locale: locale(),
    retries: 3,
    timeoutMs: 5000,
    events: [],
    severities: [],
  }
  const person = {
    id: 'duty',
    name: 'On-call',
    approved: true,
    locale: locale(),
    mutedUntil: 0,
    events: [],
    severities: [],
  }
  let channels: Channel[] = [
    {
      ...channel('bot', { ...base, name: 'Telegram', kind: 'telegram', enabled: telegram() }),
      recipients: [person],
      lastSuccess: past,
    },
    {
      ...channel('mail', {
        ...base,
        name: 'Operations',
        kind: 'email',
        enabled: true,
        host: 'smtp.example.org',
        port: 587,
        username: 'ops',
        sender: 'EngiCloud',
        from: 'ops@example.org',
        tls: 'starttls',
        emails: ['ops@example.org'],
      }),
      lastSuccess: past,
    },
    {
      ...channel('hook', { ...base, name: 'Help desk', kind: 'webhook', enabled: true }),
      errors: 1,
      error: 'timeout',
    },
  ]
  let rules: Rule[] = [
    {
      id: 'production',
      name: 'Production',
      enabled: true,
      override: false,
      servers: [],
      tags: ['production'],
      country: '',
      provider: '',
      events: [],
      severities: ['critical'],
      monitors: [],
      services: [],
      days: [],
      start: '00:00',
      end: '00:00',
      timezone: 'UTC',
      channels: ['bot', 'mail'],
      recipients: [],
      delaySec: 60,
      reminders: [900, 1800, 3600],
      escalateChannels: ['hook'],
    },
  ]
  let quiet: Quiet = {
    enabled: false,
    start: '22:00',
    end: '07:00',
    days: [],
    timezone: 'UTC',
    criticalBypass: true,
    summary: true,
  }
  let reports: Schedule[] = (['daily', 'weekly'] as const).map((period) => ({
    period,
    enabled: false,
    day: 1,
    time: '09:00',
    timezone: 'UTC',
    channels: ['mail'],
    recipients: [],
    metrics: [],
  }))
  let counter = 0
  type Job = Delivery & { channelId: string }
  const initial = {
    incidentId: incidents()[0]?.id,
    time: past,
    phase: 'opened',
    attempts: 1,
    error: null,
    next: null,
    status: 'delivered',
  } as const
  let queue: Job[] = [
    {
      ...initial,
      id: '01',
      channel: 'Help desk',
      channelId: 'hook',
      recipient: 'HTTPS',
      status: 'failed',
      attempts: 4,
      error: 'timeout',
    },
    { ...initial, id: '02', channel: 'Operations', channelId: 'mail', recipient: 'ops@example.org' },
    { ...initial, id: '03', channel: 'Telegram', channelId: 'bot', recipient: person.name },
  ]
  const get = (id: string) => {
    const row = channels.find((ch) => ch.id === id)
    if (!row) throw new Error('404')
    return row
  }
  const replace = (id: string, values: Partial<Channel>) => {
    channels = channels.map((row) => (row.id === id ? { ...row, ...values } : row))
  }
  const cancel = (id: string) => {
    queue = queue.map((job) =>
      job.channelId === id && job.next != null ? { ...job, status: 'cancelled', next: null } : job,
    )
  }
  return {
    async inbox(filter, q, page) {
      const names = new Map(inventory().map((s) => [s.id, s.name]))
      const rows = incidents()
        .flatMap((e) => {
          const notice = (phase: Notice['phase'], time: number): Notice => {
            const id = e.id + '-' + phase
            return {
              id,
              time,
              phase,
              name: e.label ?? names.get(e.serverId) ?? e.serverId,
              resource: e.resource ?? '',
              severity: e.severity,
              eventType: e.type,
              status: e.status,
              incidentId: e.id,
              read: read.has(id),
            }
          }
          return [notice('opened', e.started), ...(e.ended ? [notice('resolved', e.ended)] : [])]
        })
        .sort((a, b) => b.time - a.time)
      return pageOf(
        rows.filter(
          (n) =>
            (filter === 'all' ||
              (filter === 'unread' && !n.read) ||
              (filter === 'acknowledged' && n.status === 'acknowledged') ||
              (filter === 'resolved' && n.phase === 'resolved') ||
              (filter === 'critical' && n.severity === 'critical')) &&
            [n.name, n.eventType, n.resource].join(' ').toLowerCase().includes(q.toLowerCase().trim()),
        ),
        page,
      )
    },
    async read(ids) {
      for (const id of ids ??
        incidents().flatMap((e) => [e.id + '-opened', ...(e.ended ? [e.id + '-resolved'] : [])]))
        read.add(id)
    },
    async history(id, status, page) {
      const at = Date.now()
      queue = queue.map((job) => {
        if (job.next === null || job.next > at) return job
        const row = get(job.channelId)
        replace(row.id, { lastSuccess: at, error: null })
        return { ...job, status: 'delivered', attempts: job.attempts + 1, next: null }
      })
      return pageOf(
        queue.filter((job) => (!id || job.channelId === id) && (!status || job.status === status)),
        page,
      )
    },
    async retry(id) {
      const item = queue.find((job) => job.id === id)
      if (!item || item.status !== 'failed' || !get(item.channelId).enabled) throw new Error('409')
      queue = queue.map((job) =>
        job === item ? { ...job, status: 'retrying', error: null, next: Date.now() + 2000 } : job,
      )
    },
    async channels() {
      return channels
    },
    async saveChannel(input, id) {
      if (input.kind === 'telegram' && channels.some((row) => row.kind === 'telegram' && row.id !== id))
        throw new Error('409')
      const key = id ?? 'channel-' + ++counter
      const {
        kind,
        name,
        locale,
        events,
        severities,
        timeoutMs,
        retries,
        enabled,
        host,
        port,
        tls,
        username,
        from,
        sender,
        emails,
      } = input
      const config = {
        kind,
        name,
        locale,
        events,
        severities,
        timeoutMs,
        retries,
        enabled,
        host,
        port,
        tls,
        username,
        from,
        sender,
        emails,
      }
      if (id) {
        get(id)
        cancel(id)
        replace(id, { ...config, error: null })
      } else channels = [...channels, channel(key, config)]
      return { id: key }
    },
    async removeChannel(id) {
      cancel(id)
      channels = channels.filter((row) => row.id !== id)
    },
    async test(id) {
      const row = get(id)
      const names =
        row.kind === 'telegram'
          ? row.recipients.filter((r) => r.approved).map((r) => r.name)
          : (row.emails ?? ['HTTPS'])
      if (!row.enabled || !names.length) throw new Error('400')
      const at = Date.now()
      for (const recipient of names)
        queue.unshift({
          id: 'job-' + ++counter,
          time: at,
          channel: row.name,
          channelId: id,
          recipient,
          status: 'pending',
          attempts: 0,
          error: null,
          next: at + 2000,
          phase: 'test',
        })
    },
    async verify(id) {
      return { bot: get(id).bot ?? '' }
    },
    async code(id) {
      const row = get(id)
      if (!row.enabled || !row.bot) throw new Error('400')
      const n = ++counter
      replace(id, {
        recipients: [
          ...row.recipients,
          { ...person, id: 'group-' + n, name: 'Demo ' + n, approved: false },
        ],
      })
      return { code: '', expiresAt: 0 }
    },
    async recipient(id, key, input) {
      const row = get(id)
      const { approved, locale, events, severities, mutedUntil } = input
      replace(id, {
        recipients: row.recipients.flatMap((r) =>
          r.id !== key
            ? [r]
            : approved
              ? [{ ...r, approved, locale, events, severities, mutedUntil }]
              : [],
        ),
      })
    },
    async rules() {
      return rules
    },
    async ruleOptions() {
      return rules.map(({ id, name }) => ({ id, name }))
    },
    async saveRule(input, id) {
      const row = { ...input, id: id ?? 'rule-' + ++counter }
      rules = id ? rules.map((r) => (r.id === id ? row : r)) : [...rules, row]
      return { id: row.id }
    },
    async removeRule(id) {
      rules = rules.filter((r) => r.id !== id)
    },
    async quiet() {
      return quiet
    },
    async saveQuiet(input) {
      quiet = input
    },
    async reports() {
      return reports
    },
    async saveReport(input) {
      reports = reports.map((r) => (r.period === input.period ? input : r))
    },
    async preview(input) {
      const weekly = input.period === 'weekly'
      const t = (label: keyof typeof ru) => (locale() === 'ru' ? ru[label] : label)
      const metrics: Record<string, [keyof typeof ru, string]> = {
        servers: ['Servers', String(inventory().length)],
        monitors: ['Monitors', '5'],
        incidents: [
          'Incidents',
          String(incidents().filter((e) => e.started > Date.now() - 86400000 * (weekly ? 7 : 1)).length),
        ],
        availability: ['Availability', weekly ? '99.72% (+0.04%)' : '99.64%'],
        cpu: ['CPU', '32%'],
        memory: ['RAM', '61%'],
        traffic: ['Traffic', weekly ? '124 GB (+7%)' : '19 GB'],
        resources: ['Frequent issues', 'Gateway · HTTP 502'],
        forecast: ['Traffic forecast', '78%'],
        certificates: ['Certificates', 'Edge TLS · 4 ' + t('d')],
        mttr: ['MTTR', '12 ' + t('m')],
      }
      return {
        text: [
          t(weekly ? 'Weekly report' : 'Daily report'),
          ...Object.entries(metrics).flatMap(([key, [label, value]]) =>
            !input.metrics.length || input.metrics.includes(key) ? [t(label) + ' · ' + value] : [],
          ),
        ].join('\n'),
      }
    },
  }
}
