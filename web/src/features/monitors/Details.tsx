import { useState } from 'react'
import { Link, useNavigate, useParams, useSearch } from '@tanstack/react-router'
import { useQuery } from '@tanstack/react-query'
import { ChevronLeft, Settings } from 'lucide-react'
import { useT, rangeNames, type Key } from '@/locales'
import { usePreferences } from '@/stores/preferences'
import { useMonitor, useMonitorHistory } from '@/hooks/monitoring'
import { useServers } from '@/hooks/data'
import { services } from '@/services/api'
import type { Monitor, MonitorHistory, MonitorRange } from '@/services/api/monitors'
import { events, eventStates } from '@/features/incidents/events'
import { dateTime, duration } from '@/utils/format'
import { DataTable, Pairs } from '@/components/ui/DataTable'
import { Skeleton, Empty, Segments } from '@/components/ui'
import { Pager } from '@/components/ui/Pager'
import { Button } from '@/components/ui/button'
import { Actions, Badge, Timeline, CertificateCard } from './Controls'
import { Editor, Secrets } from './Editor'
import { names, reason, percent, latency, hasTLS } from './model'
import { ResponseChart, ResponseDetails } from './Charts'

const sections = {
  overview: 'Overview',
  response: 'Response time',
  availability: 'Availability',
  incidents: 'Incidents',
  history: 'Check history',
  certificate: 'SSL certificate',
  settings: 'Settings',
} as const satisfies Record<string, Key>
const ranges = ['1h', '6h', '24h', '7d', '30d', '90d'] as const

function Incidents({ id }: { id: string }) {
  const t = useT(),
    prefs = usePreferences((s) => s.settings)
  const [page, change] = useState(1)
  const { data } = useQuery({
    queryKey: ['events', 'monitor', id, page],
    queryFn: () => services.incidents.page({ monitor: id, page, limit: 25 }),
  })
  if (!data) return <Skeleton />
  return (
    <>
      {!data.items.length ? (
        <Empty title={t('No incidents')} />
      ) : (
        <section className="panel section">
          <DataTable
            headers={['Incident', 'Status', 'Started at', 'Ended at']}
            rows={data.items.map((e) => [
              <Link className="accent" to="/incidents" search={{ incident: e.id }}>
                {t(events[e.type])}
              </Link>,
              t(eventStates[e.status]),
              dateTime(e.started, prefs),
              e.ended ? dateTime(e.ended, prefs) : '—',
            ])}
          />
        </section>
      )}
      <Pager page={page} change={change} total={data.total} />
    </>
  )
}

function Checks({
  history,
  page,
  change,
}: {
  history: MonitorHistory
  page: number
  change: (p: number) => void
}) {
  const t = useT(),
    prefs = usePreferences((s) => s.settings)
  return (
    <>
      {!history.items.length ? (
        <Empty title={t('No data')} />
      ) : (
        <section className="panel section">
          <DataTable
            headers={['Time', 'Status', 'Response time', 'HTTP code', 'Error', 'DNS records']}
            rows={history.items.map((r) => [
              dateTime(r.time, prefs, 'date') + ' ' + dateTime(r.time, prefs, 'time'),
              <Badge status={r.status} />,
              latency(r.responseMs, t),
              r.code ?? '—',
              reason(r.error, t),
              r.records.length
                ? (prefs.privacy ? '••••' : r.records.join(', ')) +
                  (r.changed ? ' · ' + t('Changed') : '')
                : '—',
            ])}
          />
        </section>
      )}
      <Pager page={page} total={history.total} change={change} />
    </>
  )
}
function View({ monitor: m, section, at }: { monitor: Monitor; section: string; at?: number }) {
  const t = useT(),
    prefs = usePreferences((s) => s.settings),
    nav = useNavigate()
  const [opened] = useState(Date.now)
  const initial = ranges.find(
    (k) =>
      !at ||
      { '1h': 1, '6h': 6, '24h': 24, '7d': 168, '30d': 720, '90d': 2160 }[k] * 3600000 >= opened - at,
  )
  const [range, set] = useState<MonitorRange>(at ? (initial ?? '90d') : '24h')
  const [page, change] = useState(1)
  const [edit, show] = useState(false)
  const { data: servers = [] } = useServers()
  const { id, config: c } = m
  const server = servers.find((s) => s.id === c.serverId)
  const period = ['overview', 'response', 'history', 'availability'].includes(section)
  const { data: history } = useMonitorHistory(id, range, page, period && section !== 'availability')
  const { data: availability } = useQuery({
    queryKey: ['monitors', id, 'availability', range],
    queryFn: () => services.monitors.availability(id, range),
    enabled: section === 'overview' || section === 'availability',
    refetchInterval: 60000,
    staleTime: 10000,
  })
  const stamp = (time: number | null) =>
    time ? dateTime(time, prefs, 'date') + ' ' + dateTime(time, prefs, 'time') : '—'
  const label = (k: MonitorRange) => t(k === '90d' ? '90D' : rangeNames[k])
  const stampAt = at && initial ? at : undefined
  return (
    <div className="stack monitoring">
      <Link className="row muted text-sm self-start" to="/monitors">
        <ChevronLeft />
        {t('Monitors')}
      </Link>
      <div className="title-row wrap">
        <div className="row wrap">
          <h1 className="break-words">{c.name}</h1>
          <Badge status={m.status} />
        </div>
        <Actions monitor={m} detail />
      </div>
      <div className="row wrap metadata">
        <span>{names[c.type]}</span>
        {c.address && (
          <span className="mono">
            {prefs.privacy ? '••••' : c.address + (c.port ? ':' + c.port : '')}
          </span>
        )}
        {server && (
          <Link className="accent" to="/servers/$id" params={{ id: server.id }}>
            {server.name}
          </Link>
        )}
        {c.tags.map((tag) => (
          <span key={tag} className="tag">
            {tag}
          </span>
        ))}
      </div>
      <div className="tabs-row">
        <div className="tabs">
          {Object.entries(sections)
            .filter(([k]) => k !== 'certificate' || hasTLS(c.type))
            .map(([k, v]) => (
              <button
                key={k}
                aria-pressed={k === section}
                onClick={() =>
                  nav({
                    to: '/monitors/$id',
                    params: { id },
                    search: { section: k },
                    resetScroll: false,
                  })
                }
              >
                {t(v)}
              </button>
            ))}
        </div>
      </div>
      {period && (
        <div className="row wrap">
          <Segments
            options={ranges}
            value={range}
            onChange={(next) => {
              set(next)
              change(1)
            }}
            label={label}
          />
          {at && (
            <span className="muted text-sm">
              {t('Incident time')} · {stamp(at)}
            </span>
          )}
        </div>
      )}
      {section === 'overview' && (
        <>
          <div className="panel padded">
            <Pairs
              pairs={[
                ['Last check', stamp(m.lastCheck)],
                ['Next check', stamp(m.nextCheck)],
                ['Last success', stamp(m.lastSuccess)],
                ['Response time', latency(m.responseMs, t)],
                ['HTTP code', m.code ?? '—'],
                ['Error', reason(m.error, t)],
              ]}
            />
          </div>
          {c.description && <p className="muted break-words">{c.description}</p>}
        </>
      )}
      {(section === 'overview' || section === 'availability') &&
        (availability ? (
          <section className="stack panel padded">
            <div className="title-row wrap">
              <h2>{t('Availability history')}</h2>
              <span className="mono">{percent(availability.percent)}</span>
            </div>
            <Timeline bins={availability.bins} />
            <div className="title-row wrap muted text-xs">
              <span>{stamp(availability.bins.at(0)?.start ?? null)}</span>
              <span>{stamp(availability.bins.at(-1)?.end ?? null)}</span>
            </div>
            <Pairs
              pairs={[
                ['Observed', availability.observedMs ? duration(availability.observedMs, t) : '—'],
                ['Downtime', availability.observedMs ? duration(availability.downMs, t) : '—'],
              ]}
            />
          </section>
        ) : (
          <Skeleton />
        ))}
      {section === 'overview' && c.type !== 'heartbeat' && (
        <ResponseChart history={history} range={range} />
      )}
      {section === 'response' &&
        (history ? (
          <>
            <div className="panel padded">
              <Pairs
                pairs={[
                  ['Min', latency(history.stats.min, t)],
                  ['Avg', latency(history.stats.avg, t)],
                  ['Max', latency(history.stats.max, t)],
                  ['Successful checks', percent(history.stats.success)],
                  ['P50', latency(history.stats.p50, t)],
                  ['P95', latency(history.stats.p95, t)],
                  ['P99', latency(history.stats.p99, t)],
                ]}
              />
            </div>
            <ResponseDetails history={history} range={range} at={stampAt} />
          </>
        ) : (
          <Skeleton />
        ))}
      {section === 'history' &&
        (history ? <Checks history={history} page={page} change={change} /> : <Skeleton />)}
      {section === 'incidents' && <Incidents id={id} />}
      {section === 'certificate' && <CertificateCard monitor={m} />}
      {section === 'settings' && (
        <>
          <section className="panel padded stack">
            <div className="title-row wrap">
              <h2>{t('Settings')}</h2>
              <Button onClick={() => show(true)}>
                <Settings />
                {t('Edit monitor')}
              </Button>
            </div>
            <Pairs
              pairs={[
                ['Check interval', duration(c.interval * 1000, t)],
                ['Timeout (ms)', c.type === 'heartbeat' ? '—' : c.timeoutMs],
                ['Failures to alert', c.failures],
                ['Successes to recover', c.successes],
                ['Maintenance mode', t(c.maintenance ? 'Yes' : 'No')],
                ['Enabled', t(c.enabled ? 'Yes' : 'No')],
              ]}
            />
          </section>
          {c.type === 'heartbeat' && <Secrets monitor={m} />}
        </>
      )}
      {edit && <Editor id={id} initial={c} close={() => show(false)} saved={() => show(false)} />}
    </div>
  )
}
export default function Details() {
  const { id } = useParams({ from: '/layout/monitors/$id' })
  const { section, at } = useSearch({ from: '/layout/monitors/$id' })
  const { data, isPending, error, refetch } = useMonitor(id)
  const t = useT()
  if (isPending) return <Skeleton />
  if (!data || error?.message === '404')
    return (
      <Empty title={t(error?.message === '404' ? 'Monitor not found' : 'Could not refresh monitors.')}>
        <Button onClick={() => refetch()}>{t('Retry')}</Button>
        <Link to="/monitors">{t('Monitors')}</Link>
      </Empty>
    )
  const tab =
    section &&
    Object.hasOwn(sections, section) &&
    (section !== 'certificate' || hasTLS(data.config.type))
      ? section
      : 'overview'
  return (
    <>
      {error && (
        <p role="alert" className="notice warning">
          {t('Could not refresh monitors.')}
        </p>
      )}
      <View key={id + tab + at} monitor={data} section={tab} at={at} />
    </>
  )
}
