import { useMemo } from 'react'
import { useSetting } from '@/stores/preferences'
import type { Locale, Range, Status } from '@/types'
import { ru } from './ru'

export type Key = keyof typeof ru
export type Translate = (key: Key) => string
export const translate = (locale: Locale): Translate =>
  locale === 'ru' ? (key) => ru[key] : (key) => key
export const useT = () => {
  const locale = useSetting('locale')
  return useMemo(() => translate(locale), [locale])
}
export const statusNames: Record<Status, Key> = {
  online: 'Online',
  offline: 'No agent reports',
  unknown: 'Insufficient data',
  critical: 'Critical',
  warning: 'Warning',
  maintenance: 'Maintenance',
}
export const rangeNames: Record<Range, Key> = {
  live: 'Live',
  '1h': '1H',
  '6h': '6H',
  '24h': '24H',
  '7d': '7D',
  '30d': '30D',
}
export function cityName(city: string, t: Translate) {
  return Object.hasOwn(ru, city) ? t(city as Key) : city
}
