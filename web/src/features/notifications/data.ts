import { useRef, useState } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { toast } from 'sonner'
import { useT, type Key } from '@/locales'
import { services } from '@/services/api'
import { usePreferences } from '@/stores/preferences'
import { dateTime } from '@/utils/format'

export const api = services.notifications
export function useNotifications<T>(key: unknown[], queryFn: () => Promise<T>, refetchInterval = 30000) {
  return useQuery({
    queryKey: ['notifications', ...key],
    queryFn,
    staleTime: 5000,
    refetchInterval,
    throwOnError: false,
  })
}
export const useChannels = () => useNotifications(['channels'], api.channels)
export function useDate() {
  const prefs = usePreferences((s) => s.settings)
  return (value: number | null) => (value == null ? '—' : dateTime(value, prefs))
}

const messages: Record<string, Key> = {
  '400': 'Check the fields and delivery settings.',
  '403': 'Check the current owner password.',
  '404': 'This item is no longer available.',
  '409': 'The item has changed or this action is unavailable. Refresh the list.',
  '422': 'Check the fields and delivery settings.',
  '429': 'Please wait before trying again.',
  '502': 'Telegram verification failed. Check the token and connection.',
}
// Keep credentials and one-time codes out of query and mutation caches.
export function useAction() {
  const t = useT(),
    client = useQueryClient(),
    pending = useRef(false)
  const [busy, setBusy] = useState(false)
  async function run(action: () => Promise<unknown>, message?: Key, refresh = true) {
    if (pending.current) return false
    pending.current = true
    setBusy(true)
    try {
      await action()
      if (message) toast.success(t(message))
      if (refresh) await client.invalidateQueries({ queryKey: ['notifications'] })
      return true
    } catch (error) {
      const code = error instanceof Error ? error.message : ''
      toast.error(t(Object.hasOwn(messages, code) ? messages[code] : 'Something went wrong'))
      return false
    } finally {
      pending.current = false
      setBusy(false)
    }
  }
  return { busy, run }
}

const reasons: Record<string, Key> = {
  timeout: 'Delivery timed out',
  dns: 'Could not resolve the host',
  connection: 'Connection failed',
  tls: 'TLS verification failed',
  sender: 'Invalid sender',
  recipient: 'Invalid recipient',
  smtp: 'SMTP connection failed',
  smtpRejected: 'SMTP rejected the message. Check the login and addresses.',
  blocked: 'Destination blocked',
  http5xx: 'Remote server unavailable',
  rejected: 'Request rejected',
  rateLimit: 'Rate limit exceeded',
  revoked: 'Access revoked',
  muted: 'Notifications muted',
  telegram: 'Telegram API unavailable',
  telegramResponse: 'Telegram API unavailable',
  pollConflict: 'Another client is polling this bot',
  closed: 'Incident closed',
  maintenance: 'Maintenance',
  offline: 'No agent reports',
  quiet: 'Quiet hours',
  quietNoSummary: 'Quiet hours',
  token: 'Invalid bot token',
  template: 'Message formatting failed',
  payload: 'Message formatting failed',
  size: 'Payload too large',
  url: 'Invalid HTTPS URL',
}
export function deliveryReason(code: string): Key {
  const reason = code.replace(/^poll\./, '')
  return Object.hasOwn(reasons, reason) ? reasons[reason] : 'Delivery failed'
}
