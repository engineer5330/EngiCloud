import type { Channel, Rule } from '@/services/api/notifications'

export function reminders(input: string, delay: number) {
  if (!input.trim()) return []
  const parts = input.split(',').map((s) => s.trim())
  if (parts.length > 8 || parts.some((s) => !/^\d+$/.test(s))) return null
  const values = parts.map(Number)
  return values.every((v, i) => v > (i ? values[i - 1] : delay) && v <= 604800) ? values : null
}

export function newRule(timezone: string): Omit<Rule, 'id'> {
  return {
    name: '',
    enabled: true,
    override: false,
    servers: [],
    tags: [],
    country: '',
    provider: '',
    events: [],
    severities: [],
    monitors: [],
    services: [],
    days: [],
    start: '00:00',
    end: '00:00',
    timezone,
    channels: [],
    recipients: [],
    delaySec: 0,
    reminders: [],
    escalateChannels: [],
  }
}

export function people(rows: Channel[], ids: string[], privacy: boolean) {
  const values = new Map<string, string>()
  for (const row of rows) {
    if (!ids.includes(row.id)) continue
    const choices: [string, string][] =
      row.kind === 'telegram'
        ? row.recipients.filter((r) => r.approved).map((r) => [r.id, r.name])
        : (row.emails ?? []).map((mail) => [mail, mail])
    choices.forEach(([id, name], index) =>
      values.set(id, row.name + ' · ' + (privacy ? '••• ' + (index + 1) : name)),
    )
  }
  return Array.from(values)
}
