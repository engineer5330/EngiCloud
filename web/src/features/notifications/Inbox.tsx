import { useState, useEffect } from 'react'
import { Link } from '@tanstack/react-router'
import { CheckCheck, MailOpen, RotateCw } from 'lucide-react'
import { Confirm, Empty, SearchBox, Select, Skeleton } from '@/components/ui'
import { Button } from '@/components/ui/button'
import { Pager } from '@/components/ui/Pager'
import { DataTable } from '@/components/ui/DataTable'
import { events, eventStates, severities } from '@/features/incidents/events'
import { useT, type Key } from '@/locales'
import { useSetting } from '@/stores/preferences'
import type { InboxFilter, Delivery, DeliveryStatus } from '@/services/api/notifications'
import { api, useNotifications, useChannels, useAction, useDate, deliveryReason } from './data'
import { LoadError } from './Shared'

const filters: Record<InboxFilter, Key> = {
  all: 'All',
  unread: 'Unread',
  critical: 'Critical',
  acknowledged: 'Acknowledged',
  resolved: 'Resolved',
}
const phase: Record<string, Key> = {
  opened: 'Incident opened',
  escalated: 'Escalation',
  resolved: 'Recovery',
  test: 'Test notification',
  reminder: 'Reminder',
  summary: 'Summary',
  daily: 'Daily report',
  weekly: 'Weekly report',
}
const states: Record<DeliveryStatus, Key> = {
  pending: 'Pending',
  sending: 'Sending',
  delivered: 'Delivered',
  failed: 'Failed',
  retrying: 'Retrying',
  cancelled: 'Cancelled',
  suppressed: 'Suppressed',
}

function Phase({ value }: { value: Delivery['phase'] }) {
  const t = useT()
  const days = /^threshold:(\d+)$/.exec(value)?.[1]
  return days ? (
    <span>
      {t('Certificate warning')} · {days} {t('d')}
    </span>
  ) : (
    <span>{t(Object.hasOwn(phase, value) ? phase[value] : 'Event')}</span>
  )
}
function IncidentLink({ id }: { id: string }) {
  const t = useT()
  return (
    <Link className="accent" to="/incidents" search={{ incident: id }}>
      {t('Incident')} #{id}
    </Link>
  )
}

export function Inbox() {
  const t = useT(),
    date = useDate(),
    privacy = useSetting('privacy')
  const [page, setPage] = useState(1),
    [filter, setFilter] = useState<InboxFilter>('all')
  const [query, setQuery] = useState(''),
    [search, setSearch] = useState('')
  const { busy, run } = useAction()
  useEffect(() => {
    const timer = setTimeout(() => {
      setPage(1)
      setSearch(query.trim())
    }, 250)
    return () => clearTimeout(timer)
  }, [query])
  const { data, isError, refetch } = useNotifications(['inbox', filter, search, page], () =>
    api.inbox(filter, search, page),
  )
  async function read(ids?: string[]) {
    if (
      (await run(() => api.read(ids), 'Marked as read')) &&
      filter === 'unread' &&
      (!ids || data?.items.length === 1)
    )
      setPage(1)
  }
  return (
    <>
      <div className="nt-toolbar row wrap">
        <SearchBox
          value={query}
          onChange={(v) => setQuery(v.slice(0, 64))}
          placeholder={t('Search notifications…')}
        />
        <Select
          aria-label={t('Filters')}
          value={filter}
          options={Object.entries(filters).map(([k, v]) => [k, t(v)])}
          onChange={(e) => {
            setPage(1)
            setFilter(e.target.value as InboxFilter)
          }}
        />
        <Button disabled={busy || !data} onClick={() => read()}>
          <CheckCheck />
          {t('Mark all as read')}
        </Button>
      </div>
      {isError && <LoadError retry={refetch} />}
      {!data && !isError && <Skeleton />}
      {data &&
        (data.items.length ? (
          <section className="panel nt-list">
            {data.items.map((item) => (
              <article key={item.id} className="nt-notice">
                <div className="stack">
                  <div className="row wrap">
                    <span className={'badge ' + (item.phase === 'resolved' ? 'success' : item.severity)}>
                      {t(item.phase === 'resolved' ? 'Recovery' : severities[item.severity])}
                    </span>
                    <h3>
                      {item.name} · {t(events[item.eventType] ?? 'Event')}
                      {!privacy && item.resource && ' · ' + item.resource}
                    </h3>
                    {!item.read && <span className="accent text-xs">{t('Unread')}</span>}
                  </div>
                  <div className="row wrap muted text-xs">
                    <time>{date(item.time)}</time>
                    {item.phase !== 'resolved' && <Phase value={item.phase} />}
                    <IncidentLink id={item.incidentId} />
                    <span>{t(eventStates[item.status])}</span>
                  </div>
                </div>
                {!item.read && (
                  <Button size="sm" disabled={busy} onClick={() => read([item.id])}>
                    <MailOpen />
                    {t('Mark as read')}
                  </Button>
                )}
              </article>
            ))}
          </section>
        ) : (
          <Empty title={t(search || filter !== 'all' ? 'No results found' : 'No new notifications')} />
        ))}
      {data && <Pager page={page} change={setPage} total={data.total} />}
    </>
  )
}

export function History() {
  const t = useT(),
    date = useDate(),
    privacy = useSetting('privacy')
  const [page, setPage] = useState(1),
    [status, setStatus] = useState(''),
    [channel, setChannel] = useState('')
  const [retry, setRetry] = useState<string>()
  const channels = useChannels(),
    { run } = useAction()
  const { data, isError, refetch } = useNotifications(
    ['history', channel, status, page, privacy],
    () => api.history(channel, status, page),
    5000,
  )
  return (
    <>
      <div className="nt-toolbar row wrap">
        <Select
          aria-label={t('Channel')}
          value={channel}
          options={[
            ['', t('All channels')],
            ...(channels.data ?? []).map<[string, string]>((ch) => [ch.id, ch.name]),
          ]}
          onChange={(e) => {
            setChannel(e.target.value)
            setPage(1)
          }}
        />
        <Select
          aria-label={t('Status')}
          value={status}
          options={[
            ['', t('All statuses')],
            ...Object.entries(states).map<[string, string]>(([k, v]) => [k, t(v)]),
          ]}
          onChange={(e) => {
            setStatus(e.target.value)
            setPage(1)
          }}
        />
        <Button onClick={() => refetch()}>
          <RotateCw />
          {t('Refresh')}
        </Button>
      </div>
      {isError && <LoadError retry={refetch} />}
      {!data && !isError && <Skeleton />}
      {data &&
        (data.items.length ? (
          <div className="panel nt-history">
            <DataTable
              headers={[
                'Time',
                'Channel',
                'Recipient',
                'Event',
                'Status',
                'Attempts',
                'Next attempt',
                'Actions',
              ]}
              rows={data.items.map((row) => [
                date(row.time),
                row.channel,
                privacy ? '•••' : row.recipient === 'webhook' ? 'HTTPS' : row.recipient,
                <div>
                  <Phase value={row.phase} />
                  {row.incidentId && (
                    <div>
                      <IncidentLink id={row.incidentId} />
                    </div>
                  )}
                </div>,
                <div>
                  <span
                    className={
                      'badge ' +
                      (row.status === 'failed'
                        ? 'danger'
                        : row.status === 'delivered'
                          ? 'success'
                          : row.status === 'retrying'
                            ? 'warning'
                            : 'muted')
                    }
                  >
                    {t(states[row.status])}
                  </span>
                  {row.error && <p className="text-xs muted mt-1">{t(deliveryReason(row.error))}</p>}
                </div>,
                row.attempts,
                date(row.next),
                row.status === 'failed' ? (
                  <Button size="sm" onClick={() => setRetry(row.id)}>
                    {t('Retry')}
                  </Button>
                ) : (
                  '—'
                ),
              ])}
            />
          </div>
        ) : (
          <Empty title={t('No deliveries')} />
        ))}
      {data && <Pager page={page} change={setPage} total={data.total} />}
      {retry && (
        <Confirm
          title={t('Retry delivery?')}
          description={t(
            'The provider may already have accepted the message. Retrying could send a duplicate.',
          )}
          action={t('Retry')}
          onClose={() => setRetry(undefined)}
          onConfirm={async () => {
            await run(() => api.retry(retry), 'Delivery queued')
            setRetry(undefined)
          }}
        />
      )}
    </>
  )
}
