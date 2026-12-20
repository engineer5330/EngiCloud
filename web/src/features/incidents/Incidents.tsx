import { useState } from 'react'
import { useNavigate, useSearch, Link } from '@tanstack/react-router'
import { Check, ChevronRight } from 'lucide-react'
import { useMonitors } from '@/hooks/monitoring'
import { EventTimeline, Statistics } from './Timeline'
import { useServers, useMetrics, client } from '@/hooks/data'
import { usePreferences } from '@/stores/preferences'
import { useT, type Key } from '@/locales'
import { eventTypes, type Incident, type Server } from '@/types'
import { dateTime, duration, number, calendarBoundary } from '@/utils/format'
import { Button } from '@/components/ui/button'
import { Field, Modal, Select, SearchBox, Empty, Tip, Skeleton } from '@/components/ui'
import { Pairs } from '@/components/ui/DataTable'
import { services } from '@/services/api'
import { reportError } from '@/utils/actions'
import { sources, valueUnit, describe, matchingTypes, events, eventStates, severities } from './events'
import { keepPreviousData, useQuery } from '@tanstack/react-query'

function Availability({ host }: { host: string }) {
  const [period, set] = useState(30)
  const { data } = useQuery({
    queryKey: ['events', 'availability', host, period],
    queryFn: () => services.incidents.availability(host, period),
  })
  const { percent, days } = data ?? { percent: null, days: [] }
  const t = useT(),
    prefs = usePreferences((s) => s.settings)
  return (
    <div className="panel padded stack availability">
      <div className="title-row">
        <h2>{t('Availability history')}</h2>
        <Select
          aria-label={t('Monitoring interval')}
          value={period}
          onChange={(e) => set(Number(e.target.value))}
          options={[1, 7, 30].map<[string, string]>((n) => [String(n), n + ' ' + t('d')])}
        />
        <span className="mono">{percent === null ? '—' : percent.toFixed(3) + '%'}</span>
      </div>
      <div className="timeline">
        {days.map((d) => (
          <Tip
            text={
              dateTime(d.start, prefs, 'date') +
              ' · ' +
              (d.value === null ? '—' : d.value.toFixed(2) + '%')
            }
            key={d.start}
          >
            <span
              tabIndex={0}
              aria-label={dateTime(d.start, prefs, 'date') + ' ' + (d.value?.toFixed(2) ?? '—') + '%'}
              className={
                d.value === null
                  ? 'muted'
                  : d.down > 0
                    ? d.value < 98
                      ? 'critical'
                      : 'warning'
                    : 'success'
              }
            />
          </Tip>
        ))}
      </div>
      <div className="flex justify-between text-xs muted">
        <span>{days[0] ? dateTime(days[0].start, prefs, 'date') : '—'}</span>
        <span>{t('Today')}</span>
      </div>
    </div>
  )
}
function State({ event }: { event: Incident }) {
  const t = useT()
  return (
    <span className={'badge ' + (event.status === 'active' ? 'active-event' : event.status)}>
      <i className="dot" />
      {t(eventStates[event.status])}
    </span>
  )
}
function Details({
  event,
  server,
  now,
  close,
}: {
  event: Incident
  server?: Server
  now: number
  close: () => void
}) {
  const t = useT(),
    prefs = usePreferences((s) => s.settings)
  async function acknowledge() {
    try {
      await services.incidents.acknowledge(event.id)
      await client.invalidateQueries({ queryKey: ['events'] })
    } catch {
      reportError()
    }
  }
  return (
    <Modal title={t(events[event.type])} onClose={close}>
      <div className="stack incident-detail">
        <p className="muted">{describe(event, t)}</p>
        <Pairs
          pairs={[
            [
              sources[event.source ?? 'server'] ?? 'Resource',
              event.monitorId ? (
                <Link className="accent" to="/monitors/$id" params={{ id: event.monitorId }}>
                  {event.label ?? t('Monitor')}
                </Link>
              ) : server ? (
                <Link className="accent" to="/servers/$id" params={{ id: server.id }}>
                  {server.name}
                </Link>
              ) : (
                (event.label ?? t('Core'))
              ),
            ],
            ['Peak value', event.peak == null ? '—' : number(event.peak) + valueUnit(event.type, t)],
            ['Status', <State event={event} />],
            ['Severity', t(severities[event.severity])],
            ['Started at', dateTime(event.started, prefs)],
            ['Duration', duration((event.ended ?? now) - event.started, t)],
          ]}
        />
        <div className="actions">
          {event.monitorId ? (
            <Button asChild>
              <Link
                to="/monitors/$id"
                params={{ id: event.monitorId }}
                search={{ section: 'response', at: event.started }}
              >
                {t('View chart')}
              </Link>
            </Button>
          ) : (
            server && (
              <Button asChild>
                <Link
                  to="/servers/$id"
                  params={{ id: server.id }}
                  search={
                    event.source === 'service'
                      ? { metric: 'service', resource: event.resource }
                      : { at: event.started, metric: event.type, resource: event.resource }
                  }
                >
                  {t(event.source === 'service' ? 'Service history' : 'View chart')}
                </Link>
              </Button>
            )
          )}
          <Button onClick={close}>{t('Close')}</Button>
          {event.status === 'active' && (
            <Button variant="default" onClick={acknowledge}>
              <Check />
              {t('Acknowledge')}
            </Button>
          )}
        </div>
        <EventTimeline key={event.id} event={event} />
      </div>
    </Modal>
  )
}
const headers: Key[] = ['Severity', 'Resource', 'Description', 'Started at', 'Duration', 'Status']
export default function Incidents() {
  const { data: servers } = useServers()
  const { data: monitors = [] } = useMonitors()
  const [source, setSource] = useState(''),
    [monitor, setMonitor] = useState('')
  const now = useMetrics().dataUpdatedAt || Date.now()
  const { incident } = useSearch({ from: '/layout/incidents' }),
    nav = useNavigate()
  const t = useT(),
    prefs = usePreferences((s) => s.settings)
  const [q, query] = useState(''),
    [host, choose] = useState(''),
    [status, state] = useState(''),
    [severity, rank] = useState(''),
    [type, kind] = useState('')
  const [start, setStart] = useState(''),
    [end, setEnd] = useState('')
  const [page, setPage] = useState(1)
  const limit = 25
  const search = q.trim().toLowerCase()
  const filters = {
    page,
    limit,
    server: host,
    source,
    monitor,
    status,
    severity,
    type,
    q: search,
    types: search ? matchingTypes(search, t) : '',
    from: calendarBoundary(start, prefs.timezone),
    until: calendarBoundary(end, prefs.timezone, true),
  }
  const result = useQuery({
    queryKey: ['events', 'page', filters],
    queryFn: () => services.incidents.page(filters),
    placeholderData: keepPreviousData,
  })
  const detail = useQuery({
    queryKey: ['events', 'id', incident],
    queryFn: () => services.incidents.page({ id: incident, page: 1, limit: 1 }),
    enabled: !!incident && /^\d+$/.test(incident),
  })
  if (!servers) return <Skeleton />
  const filtered = result.data?.items ?? []
  const pages = Math.ceil((result.data?.total ?? 0) / limit)
  const names = new Map(servers.map((s) => [s.id, s]))
  const selected = detail.data?.items[0] ?? filtered.find((e) => e.id === incident)
  const selectedServer = selected && names.get(selected.serverId)
  function change(set: (v: string) => void, v: string) {
    setPage(1)
    set(v)
  }
  const show = (incident?: string) => nav({ to: '/incidents', search: { incident }, resetScroll: false })
  const options = (label: Key, labels: Record<string, Key>): [string, string][] => [
    ['', t(label)],
    ...Object.entries(labels).map<[string, string]>(([k, v]) => [k, t(v)]),
  ]
  return (
    <div className="stack incidents">
      <div className="title-row">
        <h1>{t('Incidents')}</h1>
        <Select
          aria-label={t('Server')}
          value={host}
          onChange={(e) => {
            change(choose, e.target.value)
            if (e.target.value) setMonitor('')
          }}
          options={[['', t('All servers')], ...servers.map<[string, string]>((s) => [s.id, s.name])]}
        />
      </div>
      <Availability host={host} />
      <Statistics servers={names} monitors={new Map(monitors.map((m) => [m.id, m.config.name]))} />
      <div className="event-tools">
        <SearchBox value={q} onChange={(v) => change(query, v)} placeholder={t('Search incidents…')} />
        <Select
          aria-label={t('Severity')}
          options={options('Severity', severities)}
          value={severity}
          onChange={(e) => change(rank, e.target.value)}
        />
        <Select
          aria-label={t('Status')}
          options={options('Status', eventStates)}
          value={status}
          onChange={(e) => change(state, e.target.value)}
        />
        <Select
          aria-label={t('Type')}
          options={[['', t('Type')], ...eventTypes.map<[string, string]>((k) => [k, t(events[k])])]}
          value={type}
          onChange={(e) => change(kind, e.target.value)}
        />
      </div>
      <div className="event-dates">
        <Field label={t('Source')}>
          <Select
            options={options('All', sources)}
            value={source}
            onChange={(e) => change(setSource, e.target.value)}
          />
        </Field>
        <Field label={t('Monitor')}>
          <Select
            options={[['', t('All')], ...monitors.map<[string, string]>((m) => [m.id, m.config.name])]}
            value={monitor}
            onChange={(e) => {
              change(setMonitor, e.target.value)
              if (e.target.value) choose('')
            }}
          />
        </Field>
        <label>
          {t('Start date')}
          <input
            type="date"
            value={start}
            max={end}
            onChange={(e) => {
              change(setStart, e.target.value)
              if (end && e.target.value > end) setEnd('')
            }}
          />
        </label>
        <label>
          {t('End date')}
          <input
            type="date"
            value={end}
            min={start}
            onChange={(e) => {
              change(setEnd, e.target.value)
              if (e.target.value && e.target.value < start) setStart('')
            }}
          />
        </label>
      </div>
      {result.isPending ? (
        <Skeleton />
      ) : !filtered.length ? (
        <Empty title={t('No incidents')}>
          <Button
            onClick={() => {
              query('')
              choose('')
              setSource('')
              setMonitor('')
              state('')
              rank('')
              kind('')
              setPage(1)
              setStart('')
              setEnd('')
            }}
          >
            {t('Clear filters')}
          </Button>
        </Empty>
      ) : (
        <div className="panel table-shell">
          <table className="event-table">
            <thead>
              <tr>
                {headers.map((k) => (
                  <th key={k}>{t(k)}</th>
                ))}
                <th />
              </tr>
            </thead>
            <tbody>
              {filtered.map((e) => (
                <tr key={e.id} onClick={() => show(e.id)}>
                  <td>
                    <span className={'row ' + e.severity}>
                      <i className="dot" />
                      {t(severities[e.severity])}
                    </span>
                  </td>
                  <td>
                    {e.label ?? names.get(e.serverId)?.name ?? t('Core')}
                    <small className="block muted">
                      {t(sources[e.source ?? 'server'] ?? 'Resource')}
                    </small>
                  </td>
                  <td>
                    <button className="text-left font-medium">{t(events[e.type])}</button>
                    <small className="muted block">{describe(e, t)}</small>
                  </td>
                  <td className="mono">{dateTime(e.started, prefs)}</td>
                  <td className="mono">{duration((e.ended ?? now) - e.started, t)}</td>
                  <td>
                    <State event={e} />
                  </td>
                  <td>
                    <ChevronRight />
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {(pages > 1 || page > 1) && (
        <div className="row wrap">
          <Button disabled={page <= 1} onClick={() => setPage(page - 1)}>
            {t('Previous page')}
          </Button>
          <span className="mono">
            {page} / {Math.max(pages, 1)}
          </span>
          <Button disabled={page >= pages} onClick={() => setPage(page + 1)}>
            {t('Next page')}
          </Button>
        </div>
      )}
      {selected && <Details event={selected} server={selectedServer} close={() => show()} now={now} />}
    </div>
  )
}
