import { useState } from 'react'
import { useNavigate, useSearch, Link } from '@tanstack/react-router'
import { Check, ChevronRight } from 'lucide-react'
import { useIncidents, useServers, useMetrics, client } from '@/hooks/data'
import { usePreferences } from '@/stores/preferences'
import { useT, type Key } from '@/locales'
import { eventTypes, type Incident, type Server } from '@/types'
import { dateTime, duration } from '@/utils/format'
import { Button } from '@/components/ui/button'
import { Modal, Select, SearchBox, Empty, Tip, Skeleton } from '@/components/ui'
import { Pairs } from '@/components/ui/DataTable'
import { services } from '@/services/api'
import { reportError } from '@/utils/actions'
import { describe, events, eventStates, severities } from './events'
import { availability } from './availability'

function Availability({ list, servers, now }: { list: Incident[]; servers: Server[]; now: number }) {
  const { percent, days } = availability(list, servers, now)
  const t = useT(),
    prefs = usePreferences((s) => s.settings)
  return (
    <div className="panel padded stack availability">
      <div className="title-row">
        <h2>{t('Availability history')}</h2>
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
        <span>{t('30 days ago')}</span>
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
  server: Server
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
              'Server',
              <Link className="accent" to="/servers/$id" params={{ id: server.id }}>
                {server.name}
              </Link>,
            ],
            ['Status', <State event={event} />],
            ['Severity', t(severities[event.severity])],
            ['Started at', dateTime(event.started, prefs)],
            ['Duration', duration((event.ended ?? now) - event.started, t)],
          ]}
        />
        <div className="actions">
          <Button onClick={close}>{t('Close')}</Button>
          {event.status === 'active' && (
            <Button variant="default" onClick={acknowledge}>
              <Check />
              {t('Acknowledge')}
            </Button>
          )}
        </div>
      </div>
    </Modal>
  )
}
const headers: Key[] = ['Severity', 'Server', 'Description', 'Started at', 'Duration', 'Status']
export default function Incidents() {
  const { data: list } = useIncidents(),
    { data: servers } = useServers()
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
  if (!list || !servers) return <Skeleton />
  const names = new Map(servers.map((s) => [s.id, s]))
  const selected = list.find((e) => e.id === incident)
  const selectedServer = selected && names.get(selected.serverId)
  const filtered = list.filter(
    (e) =>
      (!host || host === e.serverId) &&
      (!status || status === e.status) &&
      (!type || type === e.type) &&
      (!severity || severity === e.severity) &&
      [names.get(e.serverId)?.name, t(events[e.type]), describe(e, t)]
        .join(' ')
        .toLowerCase()
        .includes(q.trim().toLowerCase()),
  )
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
          onChange={(e) => choose(e.target.value)}
          options={[['', t('All servers')], ...servers.map<[string, string]>((s) => [s.id, s.name])]}
        />
      </div>
      <Availability list={list} servers={servers.filter((s) => !host || s.id === host)} now={now} />
      <div className="event-tools">
        <SearchBox value={q} onChange={query} placeholder={t('Search incidents…')} />
        <Select
          aria-label={t('Severity')}
          options={options('Severity', severities)}
          value={severity}
          onChange={(e) => rank(e.target.value)}
        />
        <Select
          aria-label={t('Status')}
          options={options('Status', eventStates)}
          value={status}
          onChange={(e) => state(e.target.value)}
        />
        <Select
          aria-label={t('Type')}
          options={[['', t('Type')], ...eventTypes.map<[string, string]>((k) => [k, t(events[k])])]}
          value={type}
          onChange={(e) => kind(e.target.value)}
        />
      </div>
      {!filtered.length ? (
        <Empty title={t('No incidents')}>
          <Button
            onClick={() => {
              query('')
              choose('')
              state('')
              rank('')
              kind('')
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
                  <td>{names.get(e.serverId)?.name}</td>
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
      {selected && selectedServer && (
        <Details event={selected} server={selectedServer} close={() => show()} now={now} />
      )}
    </div>
  )
}
