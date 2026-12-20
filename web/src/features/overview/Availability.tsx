import { useState } from 'react'
import { Link } from '@tanstack/react-router'
import { useQuery } from '@tanstack/react-query'
import { Activity, SlidersHorizontal } from 'lucide-react'
import { useT } from '@/locales'
import { usePreferences, useSetting, update } from '@/stores/preferences'
import { useConnection } from '@/stores/connection'
import { useServers, useIncidentStats } from '@/hooks/data'
import { useMonitors, useMonitorHistory } from '@/hooks/monitoring'
import { services } from '@/services/api'
import { events } from '../incidents/events'
import { ResponseChart } from '../monitors/Charts'
import { dateTime } from '@/utils/format'
import { reportError } from '@/utils/actions'
import { Menu, Item, Select, Skeleton, Empty } from '@/components/ui'
import { Button } from '@/components/ui/button'
import { health, tones } from './health'

const blocks = {
  summary: 'Summary',
  network: 'Network activity',
  servers: 'Servers',
  recent: 'Recent incidents',
  response: 'Response time',
} as const
export function Visibility() {
  const t = useT(),
    hidden = useSetting('overviewHidden')
  return (
    <Menu
      trigger={
        <Button variant="ghost" size="icon" aria-label={t('Customize overview')}>
          <SlidersHorizontal />
        </Button>
      }
    >
      <h3>{t('Customize overview')}</h3>
      {Object.entries(blocks).map(([id, k]) => (
        <Item
          key={id}
          active={!hidden.includes(id)}
          onClick={() =>
            update({
              overviewHidden: hidden.includes(id) ? hidden.filter((x) => x !== id) : [...hidden, id],
            }).catch(reportError)
          }
        >
          {t(k)}
        </Item>
      ))}
    </Menu>
  )
}
export function Health() {
  const t = useT(),
    monitors = useMonitors(),
    servers = useServers(),
    stats = useIncidentStats()
  const connected = useConnection((s) => s.state === 'Connected')
  const fresh = connected && !monitors.isError && !servers.isError && !stats.isError
  const h = health(servers.data ?? [], monitors.data ?? [], stats.data, Date.now(), fresh)
  if (monitors.isPending || servers.isPending || stats.isPending) return <Skeleton height={85} />
  const counts = [
    [t('Servers in scope'), h.hosts ? h.online + ' / ' + h.hosts : '—'],
    [t('Monitors'), h.checks ? h.available + ' / ' + h.checks : '—'],
    [t('Services'), h.units.total ? h.units.active + ' / ' + h.units.total : '—'],
    [t('Critical'), stats.data?.activeCritical ?? '—'],
    [t('Slow'), monitors.data ? h.slow : '—'],
    [t('Expiring'), monitors.data ? h.expiring : '—'],
  ] as const
  return (
    <section className="panel health-strip">
      <div>
        <h2 className="row">
          <Activity />
          {t('Infrastructure health')}
        </h2>
        <p className={'row ' + tones[h.condition]}>
          <i className="dot" />
          {t(h.condition)}
        </p>
      </div>
      <dl title={t('Counts exclude servers under maintenance and paused or maintained monitors.')}>
        {counts.map(([label, value]) => (
          <div key={label}>
            <dt>{label}</dt>
            <dd>{value}</dd>
          </div>
        ))}
      </dl>
    </section>
  )
}
export function Recent() {
  const t = useT(),
    prefs = usePreferences((s) => s.settings)
  const { data } = useQuery({
    queryKey: ['events', 'recent'],
    queryFn: () => services.incidents.page({ page: 1, limit: 10 }),
    throwOnError: false,
  })
  const hosts = useServers().data ?? []
  const recent = data?.items.filter((e) => e.severity !== 'info').slice(0, 5)
  return (
    <section className="panel padded stack recent-incidents">
      <div className="title-row wrap">
        <h2>{t('Recent incidents')}</h2>
        <Link className="accent text-sm" to="/incidents">
          {t('View all incidents')}
        </Link>
      </div>
      {recent?.length ? (
        recent.map((e) => (
          <Link
            className="setting-row"
            aria-label={t(events[e.type]) + ' · ' + dateTime(e.started, prefs)}
            key={e.id}
            to="/incidents"
            search={{ incident: e.id }}
          >
            <i className={'dot ' + (e.ended ? 'success' : e.severity)} />
            <span className="break-words">
              {t(events[e.type])}
              <small className="block muted">
                {e.label ?? hosts.find((s) => s.id === e.serverId)?.name ?? t('Core')}
              </small>
            </span>
            <time className="mono muted">{dateTime(e.started, prefs)}</time>
          </Link>
        ))
      ) : (
        <p className="muted">{t(data ? 'No incidents' : 'No data')}</p>
      )}
    </section>
  )
}
export function Response() {
  const t = useT()
  const { data } = useMonitors()
  const monitors = data?.filter((m) => m.config.type !== 'heartbeat') ?? []
  const [selected, select] = useState('')
  const id = monitors.find((m) => m.id === selected)?.id ?? monitors[0]?.id ?? ''
  const history = useMonitorHistory(id, '24h', 1, !!id)
  if (!id) return <Empty title={t('Response time')} description={t('No data')} />
  return (
    <div className="stack response-widget">
      <div className="row">
        <Select
          aria-label={t('Monitor')}
          value={id}
          onChange={(e) => select(e.target.value)}
          options={monitors.map((m) => [m.id, m.config.name])}
        />
        <span className="muted text-xs">{t('24H')}</span>
      </div>
      <ResponseChart key={id} range="24h" history={history.data} />
    </div>
  )
}
