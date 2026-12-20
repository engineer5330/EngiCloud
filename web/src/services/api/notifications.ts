import type { Request } from './contracts'
import type { EventType, Severity, IncidentStatus } from '@/types'

export interface Notice {
  id: string
  incidentId: string
  time: number
  read: boolean
  severity: Severity
  eventType: EventType
  phase: NoticePhase
  name: string
  status: IncidentStatus
  resource: string
}
export interface Delivery {
  id: string
  time: number
  channel: string
  recipient: string
  incidentId?: string | null
  status: DeliveryStatus
  attempts: number
  error: string | null
  next: number | null
  phase: DeliveryPhase
}
export interface ChannelInput {
  kind: 'telegram' | 'email' | 'webhook'
  name: string
  enabled: boolean
  locale: 'ru' | 'en'
  events: string[]
  severities: string[]
  retries: number
  timeoutMs: number
  host?: string
  port?: number
  username?: string
  tls?: 'tls' | 'starttls'
  from?: string
  sender?: string
  emails?: string[]
}
export interface Recipient {
  id: string
  name: string
  approved: boolean
  locale: 'ru' | 'en'
  events: string[]
  severities: string[]
  mutedUntil: number
}
export interface Channel extends ChannelInput {
  id: string
  configured: boolean
  bot: string | null
  lastSuccess: number | null
  error: string | null
  errors: number
  recipients: Recipient[]
}
export interface Rule {
  id: string
  name: string
  enabled: boolean
  override: boolean
  servers: string[]
  tags: string[]
  country: string
  provider: string
  events: string[]
  severities: string[]
  monitors: string[]
  services: string[]
  days: number[]
  start: string
  end: string
  timezone: string
  channels: string[]
  recipients: string[]
  delaySec: number
  reminders: number[]
  escalateChannels: string[]
  escalateAfter?: number
}
export interface Quiet {
  enabled: boolean
  start: string
  end: string
  days: number[]
  timezone: string
  criticalBypass: boolean
  summary: boolean
}
export interface Schedule {
  period: 'daily' | 'weekly'
  enabled: boolean
  time: string
  day: number
  timezone: string
  channels: string[]
  recipients: string[]
  metrics: string[]
} // metrics servers,monitors,availability,incidents,traffic,cpu,memory,resources,certificates,forecast,mttr. [] all
export type InboxFilter = 'all' | 'unread' | 'critical' | 'acknowledged' | 'resolved'
export type DeliveryStatus =
  'pending' | 'sending' | 'delivered' | 'failed' | 'retrying' | 'cancelled' | 'suppressed'
type NoticePhase = `threshold:${number}` | 'opened' | 'escalated' | 'resolved'
type DeliveryPhase = NoticePhase | 'test' | 'reminder' | 'summary' | 'daily' | 'weekly'
type Page<T> = { items: T[]; total: number }
type Saved = { id: string }
type WriteChannel = ChannelInput & { currentPassword: string; secret?: string; url?: string }
type WriteRecipient = Omit<Recipient, 'id' | 'name'> & { currentPassword: string }

export function notificationApi(request: Request) {
  const base = '/notifications'
  const channel = (id: string) => base + '/channels/' + encodeURIComponent(id)
  const rules = () => request<Rule[]>(base + '/rules')
  return {
    inbox: (filter: InboxFilter, q: string, page: number) =>
      request<Page<Notice>>(
        base + '?' + new URLSearchParams({ filter, q, page: String(page), limit: '25' }),
      ),
    read: (ids?: string[]) => request(base + '/read', 'PUT', ids ? { ids } : {}),
    history: (channel: string, status: string, page: number) =>
      request<Page<Delivery>>(
        base +
          '/deliveries?' +
          new URLSearchParams({ channel, status, page: String(page), limit: '25' }),
      ),
    retry: (id: string) => request(base + '/deliveries/' + encodeURIComponent(id) + '/retry', 'POST'),
    channels: () => request<Channel[]>(base + '/channels'),
    saveChannel: (input: WriteChannel, id?: string) =>
      request<Saved>(id ? channel(id) : base + '/channels', id ? 'PUT' : 'POST', input),
    removeChannel: (id: string, currentPassword: string) =>
      request(channel(id), 'DELETE', { currentPassword }),
    test: (id: string) => request(channel(id) + '/test', 'POST', {}),
    verify: (id: string, currentPassword: string) =>
      request<{ bot: string }>(channel(id) + '/verify', 'POST', { currentPassword }),
    code: (id: string, currentPassword: string) =>
      request<{ code: string; expiresAt: number }>(channel(id) + '/code', 'POST', { currentPassword }),
    recipient: (id: string, person: string, input: WriteRecipient) =>
      request(channel(id) + '/recipients/' + encodeURIComponent(person), 'PUT', input),
    rules,
    ruleOptions: async (): Promise<{ id: string; name: string }[]> =>
      (await rules()).map(({ id, name }) => ({ id, name })),
    saveRule: (input: Omit<Rule, 'id'>, id?: string) =>
      request<Saved>(
        base + '/rules' + (id ? '/' + encodeURIComponent(id) : ''),
        id ? 'PUT' : 'POST',
        input,
      ),
    removeRule: (id: string) => request(base + '/rules/' + encodeURIComponent(id), 'DELETE'),
    quiet: () => request<Quiet>(base + '/quiet'),
    saveQuiet: (input: Quiet) => request(base + '/quiet', 'PUT', input),
    reports: () => request<Schedule[]>('/reports'),
    saveReport: (input: Schedule) => request('/reports/' + input.period, 'PUT', input),
    preview: (input: Schedule) => request<{ text: string }>('/reports/preview', 'POST', input),
  }
}
export type NotificationApi = ReturnType<typeof notificationApi>
