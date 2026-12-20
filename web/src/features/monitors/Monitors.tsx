import { useState } from 'react'
import { Link, useNavigate } from '@tanstack/react-router'
import { Plus } from 'lucide-react'
import { useT, type Key } from '@/locales'
import { useMonitors } from '@/hooks/monitoring'
import { useServers } from '@/hooks/data'
import { usePreferences } from '@/stores/preferences'
import { Empty, SearchBox, Select, Skeleton } from '@/components/ui'
import { Button } from '@/components/ui/button'
import { DataTable } from '@/components/ui/DataTable'
import { Pager } from '@/components/ui/Pager'
import { dateTime } from '@/utils/format'
import { Badge, Actions, Timeline, CertificateCard } from './Controls'
import { names, states, summary, filtered, filters, percent, latency, hasTLS } from './model'
import { Editor } from './Editor'

export default function Monitors() {
  const t = useT(),
    nav = useNavigate(),
    prefs = usePreferences((s) => s.settings)
  const [newMonitor, create] = useState(false)
  const [certificates, show] = useState(false)
  const [f, set] = useState(filters)
  const [page, change] = useState(1)
  const { data: servers = [] } = useServers()
  const result = useMonitors()
  const rows = result.data ?? []
  const { average, count, percent: uptime } = summary(rows)
  const totals: [Key, number | string, string?][] = [
    ['Total', rows.length],
    ['Up', count('up'), 'success'],
    ['Down', count('down'), 'critical'],
    ['Slow', count('slow'), 'warning'],
    ['Maintenance', count('maintenance'), 'maintenance'],
    ['Paused', count('paused'), 'muted'],
    ['Avg response', latency(average, t)],
    ['Availability · 30D', percent(uptime)],
  ]
  const tags = [...new Set(rows.flatMap((m) => m.config.tags))].sort()
  const matches = filtered(rows, f, prefs.privacy).filter((m) => !certificates || hasTLS(m.config.type))
  const current = Math.min(page, Math.max(1, Math.ceil(matches.length / 25)))
  const list = matches.slice((current - 1) * 25, current * 25)
  const patch = (value: Partial<typeof filters>) => {
    change(1)
    set({ ...f, ...value })
  }
  const select = (key: keyof typeof filters, label: Key, options: ([string, string] | string)[]) => (
    <Select
      value={f[key]}
      aria-label={t(label)}
      options={[['', t(label)], ...options]}
      onChange={(e) => patch({ [key]: e.target.value })}
    />
  )
  const time = (stamp: number | null) =>
    stamp == null ? (
      '—'
    ) : (
      <time className="monitor-time">
        {dateTime(stamp, prefs, 'date')} <span>{dateTime(stamp, prefs, 'time')}</span>
      </time>
    )
  return (
    <div className="stack monitoring">
      <div className="title-row wrap">
        <h1>{t('Monitors')}</h1>
        <Button variant="default" onClick={() => create(true)}>
          <Plus />
          {t('Create monitor')}
        </Button>
      </div>
      {result.isError && (
        <div className="row wrap notice" role="alert">
          {t('Could not refresh monitors.')}
          <Button onClick={() => result.refetch()}>{t('Retry')}</Button>
        </div>
      )}
      {result.isPending ? (
        <Skeleton />
      ) : (
        result.data && (
          <>
            <dl className="panel availability-totals">
              {totals.map(([key, n, color]) => (
                <div key={key}>
                  <dt>{t(key)}</dt>
                  <dd className={color}>{n}</dd>
                </div>
              ))}
            </dl>
            <div className="tabs-row">
              <div className="tabs">
                {(['Monitors', 'Certificates'] as const).map((k, i) => (
                  <button
                    key={k}
                    aria-pressed={certificates === !!i}
                    onClick={() => {
                      show(!!i)
                      patch(filters)
                    }}
                  >
                    {t(k)}
                  </button>
                ))}
              </div>
            </div>
            <div className="monitor-filters">
              <SearchBox
                value={f.q}
                onChange={(q) => patch({ q })}
                placeholder={t('Search monitors…')}
              />
              {select(
                'status',
                'Status',
                Object.entries(states).map(([k, v]) => [k, t(v)]),
              )}
              {select(
                'type',
                'Type',
                Object.entries(names).filter(
                  ([type]) => !certificates || type === 'https' || type === 'tls',
                ),
              )}
              {select(
                'server',
                'All servers',
                servers.map((s) => [s.id, s.name]),
              )}
              {select('tag', 'Tags', tags)}
              {select('incident', 'Incident', [
                ['yes', t('With incident')],
                ['no', t('Without incident')],
              ])}
            </div>
            {!matches.length ? (
              <Empty title={t(rows.length ? 'No results found' : 'No monitors yet')}>
                {!!rows.length && <Button onClick={() => patch(filters)}>{t('Clear filters')}</Button>}
              </Empty>
            ) : certificates ? (
              list.map((m) => <CertificateCard key={m.id} monitor={m} />)
            ) : (
              <section className="panel section monitor-table">
                <DataTable
                  headers={[
                    'Status',
                    'Name',
                    'Type',
                    'Resource address',
                    'Response time',
                    'Uptime',
                    'Availability history',
                    'Last check',
                    'Next check',
                    'Actions',
                  ]}
                  rows={list.map((m) => [
                    <Badge status={m.status} />,
                    <Link className="monitor-link" to="/monitors/$id" params={{ id: m.id }}>
                      {m.config.name}
                    </Link>,
                    names[m.config.type],
                    <span className="monitor-target">
                      {prefs.privacy
                        ? '••••'
                        : m.config.address + (m.config.port ? ':' + m.config.port : '') || '—'}
                    </span>,
                    latency(m.responseMs, t),
                    percent(m.availability.percent),
                    <Timeline key={m.id} bins={m.availability.bins} />,
                    time(m.lastCheck),
                    time(m.nextCheck),
                    <Actions key={m.id} monitor={m} />,
                  ])}
                />
              </section>
            )}
            <Pager page={current} total={matches.length} change={change} />
          </>
        )
      )}
      {newMonitor && (
        <Editor
          close={() => create(false)}
          saved={(id) => {
            create(false)
            void nav({ to: '/monitors/$id', params: { id } })
          }}
        />
      )}
    </div>
  )
}
