import { useState } from 'react'
import { useT, type Key } from '@/locales'
import { events, severities } from '@/features/incidents/events'
import { Field, Select, Switch } from '@/components/ui'
import { Button } from '@/components/ui/button'
import { zones } from '@/utils/schedule'
import { eventTypes, type Locale } from '@/types'
import type { ChannelInput } from '@/services/api/notifications'

export function LoadError({ retry }: { retry: () => void }) {
  const t = useT()
  return (
    <div className="row wrap notice" role="alert">
      {t('Could not refresh notifications.')}
      <Button size="sm" onClick={retry}>
        {t('Retry')}
      </Button>
    </div>
  )
}
export function Toggle({
  label,
  value,
  set,
}: {
  label: Key
  value: boolean
  set: (v: boolean) => void
}) {
  const t = useT()
  return (
    <div className="setting-row">
      <span>{t(label)}</span>
      <Switch label={t(label)} checked={value} onChange={set} />
    </div>
  )
}
export function Language({ value, set }: { value: Locale; set: (v: Locale) => void }) {
  const t = useT()
  return (
    <Field label={t('Language')}>
      <Select
        value={value}
        onChange={(e) => set(e.target.value as Locale)}
        options={[
          ['en', t('English')],
          ['ru', t('Russian')],
        ]}
      />
    </Field>
  )
}
export function Zone({ value, set }: { value: string; set: (v: string) => void }) {
  const t = useT()
  return (
    <Field label={t('Time zone')}>
      <Select
        options={zones.includes(value) ? zones : [value, ...zones]}
        value={value}
        onChange={(e) => set(e.target.value)}
      />
    </Field>
  )
}
export function Choices({
  label,
  value,
  set,
  options,
  empty = 'All',
  compact = false,
  privateNames = false,
}: {
  label: Key
  value: string[]
  set: (next: string[]) => void
  options: [string, string][]
  empty?: Key
  compact?: boolean
  privateNames?: boolean
}) {
  const t = useT(),
    [search, setSearch] = useState('')
  const byId = new Map(options)
  for (const id of value)
    if (!byId.has(id)) byId.set(id, t('Unavailable') + (privateNames ? '' : ' · ' + id))
  const items = [...byId]
  const canSearch = items.length > 10
  const filtered = canSearch
    ? items.filter(([, name]) => name.toLowerCase().includes(search.toLowerCase().trim()))
    : items
  const title = (
    <>
      {t(label)} <span className="muted">· {value.length || t(empty)}</span>
    </>
  )
  const content = (
    <>
      {canSearch && (
        <input
          type="search"
          aria-label={t(label) + ' · ' + t('Search')}
          placeholder={t('Search…')}
          value={search}
          onChange={(e) => setSearch(e.target.value)}
        />
      )}
      <div className="nt-options">
        {filtered.map(([id, name]) => (
          <label key={id}>
            <input
              type="checkbox"
              checked={value.includes(id)}
              onChange={(e) => set(e.target.checked ? [...value, id] : value.filter((v) => v !== id))}
            />
            {name}
          </label>
        ))}
        {!filtered.length && <span className="muted">{t('No results found')}</span>}
      </div>
    </>
  )
  return compact ? (
    <details className="nt-group">
      <summary>{title}</summary>
      {content}
    </details>
  ) : (
    <fieldset className="nt-group">
      <legend>{title}</legend>
      {content}
    </fieldset>
  )
}

type Filters = Pick<ChannelInput, 'events' | 'severities'>
export function Filters({ value, set }: { value: Filters; set: (patch: Partial<Filters>) => void }) {
  const t = useT()
  return (
    <>
      <Choices
        label="Severity"
        options={Object.entries(severities).map(([id, name]) => [id, t(name)])}
        value={value.severities}
        set={(severities) => set({ severities })}
      />
      <Choices
        compact
        label="Event types"
        options={eventTypes.map((id) => [id, t(events[id])])}
        value={value.events}
        set={(events) => set({ events })}
      />
    </>
  )
}
