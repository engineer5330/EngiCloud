import { useState, type FormEvent } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { useT, type Key } from '@/locales'
import { usePreferences } from '@/stores/preferences'
import { dateTime, duration } from '@/utils/format'
import { Field, Skeleton, Submit } from '@/components/ui'
import { Pairs } from '@/components/ui/DataTable'
import { client, useIncidentStats, useIncidents } from '@/hooks/data'
import { services } from '@/services/api'
import { reportError } from '@/utils/actions'
import type { Incident, Server } from '@/types'
import { events } from './events'
import { reason } from '../monitors/model'

const kinds: Record<string, Key> = {
  retired: 'Monitoring configuration changed',
  opened: 'Incident opened',
  escalated: 'Escalated',
  acknowledged: 'Incident acknowledged',
  resolved: 'Service restored',
  comment: 'Owner comment',
  delivered: 'Notification delivered',
  queued: 'Notification queued',
  failed: 'Delivery failed',
  suppressed: 'Notification suppressed',
  lastSuccess: 'Last success',
  failure: 'Check failed',
  success: 'Successful check',
  renewed: 'Certificate renewed',
  threshold: 'Warning threshold reached',
}

function Related({ event }: { event: Incident }) {
  const t = useT()
  const { data = [] } = useIncidents()
  if (!event.serverId || event.ended || (event.type !== 'offline' && event.source !== 'service'))
    return null
  const same = data.filter((e) => e.id !== event.id && e.serverId === event.serverId && !e.ended)
  const rows = same.filter((e) =>
    event.type === 'offline' ? e.source === 'service' : e.type === 'offline',
  )
  if (!rows.length) return null
  return (
    <aside className="stack">
      <h3>{t('Related server and service incidents')}</h3>
      {rows.map((e) => (
        <Link className="accent break-words" key={e.id} to="/incidents" search={{ incident: e.id }}>
          {t(events[e.type])} {e.resource}
        </Link>
      ))}
    </aside>
  )
}
export function EventTimeline({ event }: { event: Incident }) {
  const t = useT(),
    prefs = usePreferences((s) => s.settings)
  const key = ['events', 'timeline', event.id]
  const { data, isError } = useQuery({
    queryKey: key,
    queryFn: () => services.incidents.timeline(event.id),
    throwOnError: false,
  })
  const [text, set] = useState(''),
    [busy, wait] = useState(false)
  async function submit(e: FormEvent) {
    e.preventDefault()
    if (!text.trim() || busy) return
    wait(true)
    try {
      await services.incidents.comment(event.id, text.trim())
      set('')
      await client.invalidateQueries({ queryKey: key })
    } catch {
      reportError()
    } finally {
      wait(false)
    }
  }
  return (
    <>
      <Related event={event} />
      <h3>{t('Timeline')}</h3>
      {isError ? (
        <p className="notice">{t('Could not load the timeline.')}</p>
      ) : !data ? (
        <Skeleton />
      ) : (
        <ol className="incident-log">
          {data.map(({ time, kind, detail }, i) => (
            <li key={i}>
              <time className="mono muted">
                {dateTime(time, prefs, 'date')} {dateTime(time, prefs, 'time')}
              </time>
              <div>
                {t(kinds[kind] ?? 'Event')}
                {detail && (
                  <p className="muted break-words">
                    {kind === 'comment' ? (prefs.privacy ? '••••' : detail) : reason(detail, t)}
                  </p>
                )}
              </div>
            </li>
          ))}
        </ol>
      )}
      <form className="stack" onSubmit={submit}>
        <Field label={t('Owner comment')}>
          <textarea
            value={text}
            maxLength={2000}
            autoComplete="off"
            onChange={(e) => set(e.target.value)}
          />
        </Field>
        <div className="row">
          <Submit busy={busy} disabled={!text.trim()}>
            {t('Add comment')}
          </Submit>
        </div>
      </form>
    </>
  )
}
export function Statistics({
  servers,
  monitors,
}: {
  servers: Map<string, Server>
  monitors: Map<string, string>
}) {
  const t = useT(),
    { data } = useIncidentStats()
  const time = (n: number | null) => (n == null ? '—' : duration(n, t))
  return (
    <details className="panel padded">
      <summary>{t('Incident statistics')}</summary>
      {data ? (
        <Pairs
          pairs={[
            ['Total', data.total],
            ['Critical', data.critical],
            ['Average duration', time(data.averageMs)],
            ['Longest incident', time(data.longestMs)],
            ['MTTR · Mean time to recovery', time(data.mttr)],
            ['MTTA · Mean time to acknowledge', time(data.mtta)],
            [
              'Servers with most incidents',
              data.servers.map((s) => (
                <div key={s.id}>
                  {servers.get(s.id)?.name ?? '—'} · {s.count}
                </div>
              )),
            ],
            [
              'Monitors with most incidents',
              data.monitors.map((s) => (
                <div key={s.id}>
                  {monitors.get(s.id) ?? '—'} · {s.count}
                </div>
              )),
            ],
          ]}
        />
      ) : (
        <p>{t('No data')}</p>
      )}
    </details>
  )
}
