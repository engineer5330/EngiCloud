import { useState, useEffect } from 'react'
import { create } from 'zustand'
import { SetupHistory } from '@/features/setup/Report'
import { Link, useParams, useSearch, useNavigate } from '@tanstack/react-router'
import { Settings2, Copy, Cpu, MemoryStick, HardDrive, Clock } from 'lucide-react'
import { useRows, useHistory } from '@/hooks/data'
import { usePreferences } from '@/stores/preferences'
import { useT, cityName } from '@/locales'
import { Empty, IconButton, Skeleton, StatusBadge } from '@/components/ui'
import { Flag } from '@/components/ui/Flag'
import { Button } from '@/components/ui/button'
import { DataTable, Pairs } from '@/components/ui/DataTable'
import { RangeSelector } from '@/components/charts/Chart'
import { OverviewCharts, ResourceCharts, type DeviceProps } from './MetricCharts'
import { rangeSpan as span, type Range, type Row } from '@/types'
import { masked, level } from '@/utils/metrics'
import { dateTime, duration, number, percent, scaled } from '@/utils/format'
import { copy } from '@/utils/actions'
import { ServerForm } from './forms'
import Network from './Network'
import Services from '../services/Services'

const tabs = ['Overview', 'Network', 'Storage', 'System', 'Services', 'Settings'] as const
type Tab = (typeof tabs)[number]
const useRange = create<{ range: Range }>(() => ({ range: 'live' }))
type Focus = { at?: number; metric?: string; resource?: string }

function LastReport({ time }: { time: number }) {
  const prefs = usePreferences((s) => s.settings)
  const [now, tick] = useState(Date.now)
  useEffect(() => {
    const timer = window.setInterval(() => tick(Date.now()), 1000)
    return () => window.clearInterval(timer)
  }, [])
  if (!time) return <>—</>
  const delay = Math.max(0, Math.floor((now - time) / 1000))
  const [unit, seconds] =
    delay >= 86400
      ? (['day', 86400] as const)
      : delay >= 3600
        ? (['hour', 3600] as const)
        : delay >= 60
          ? (['minute', 60] as const)
          : (['second', 1] as const)
  const relative = new Intl.RelativeTimeFormat(prefs.locale, { numeric: 'auto' }).format(
    -Math.floor(delay / seconds),
    unit,
  )
  return (
    <time dateTime={new Date(time).toISOString()}>
      {dateTime(time, prefs, 'date')} {dateTime(time, prefs, 'time')} · {relative}
    </time>
  )
}
function Stats({ row }: { row: Row }) {
  const t = useT(),
    { server: s, metric: m } = row
  const stats = [
    [
      Cpu,
      'CPU usage',
      percent(m.cpu),
      s.cores + ' vCPU · ' + (s.frequency ? number(s.frequency, 2) + ' GHz' : '—'),
      m.cpu,
    ],
    [
      MemoryStick,
      'Memory usage',
      percent(m.memory),
      number((s.ram * m.memory) / 100) + ' / ' + number(s.ram) + ' GB',
      m.memory,
    ],
    [
      HardDrive,
      'Disk usage',
      percent(m.disk),
      number((s.disk * m.disk) / 100) + ' / ' + number(s.disk) + ' GB',
      m.disk,
    ],
    [Clock, 'Uptime', duration(m.uptime, t), s.os, null],
  ] as const
  return (
    <div className="widgets detail-stats">
      {stats.map(([Icon, k, v, sub, n]) => (
        <article key={k} className="widget panel">
          <h3>
            <Icon />
            {t(k)}
          </h3>
          <div className="widget-body">
            <div className={'value ' + (n && n >= 70 ? level(n) : '')}>{v}</div>
          </div>
          <div className="foot">{sub}</div>
        </article>
      ))}
    </div>
  )
}
function Storage({ row, ...chart }: DeviceProps) {
  const t = useT()
  return (
    <>
      <section className="panel section">
        <h2>{t('Disks')}</h2>
        {row.metric.drives.length === 0 ? (
          <p className="muted padded">{t('No data')}</p>
        ) : (
          <DataTable
            headers={[
              'Disk',
              'Mount point',
              'File system',
              'Capacity',
              'Used',
              'Free',
              'Inodes',
              'Read',
              'Write',
              'IOPS',
            ]}
            rows={row.metric.drives.map((d) => [
              d.name,
              d.mount,
              d.fs,
              number(d.capacity) + ' GB',
              number(d.used) + ' GB',
              number(Math.max(0, d.capacity - d.used)) + ' GB',
              d.inodesUsed != null && d.inodesTotal
                ? percent((100 * d.inodesUsed) / d.inodesTotal)
                : '—',
              d.ioAvailable === false ? '—' : scaled(d.read),
              d.ioAvailable === false ? '—' : scaled(d.write),
              d.ioAvailable === false ? '—' : d.iops,
            ])}
          />
        )}
      </section>
      <ResourceCharts row={row} {...chart} kind="drive" />
    </>
  )
}
function System({ row }: { row: Row }) {
  const t = useT(),
    prefs = usePreferences((s) => s.settings)
  const { server: s, metric: m } = row,
    sys = m.system
  const zone = { ...prefs, timezone: sys.zone }
  return (
    <div className="panel padded stack">
      <h2>{t('System information')}</h2>
      <Pairs
        pairs={[
          ['Hostname', sys.hostname],
          ['Operating system', s.os],
          ['Kernel', sys.kernel],
          ['Architecture', s.arch],
          ['CPU model', s.model],
          ['CPU cores', s.cores],
          ['CPU frequency', s.frequency ? number(s.frequency, 2) + ' GHz' : '—'],
          ['Virtualization', sys.virtualization],
          ['Total RAM', number(s.ram) + ' GB'],
          ['Swap', number(sys.swap) + ' GB'],
          ['Uptime', duration(m.uptime, t)],
          ['Agent version', sys.agent || '—'],
          [
            'Agent compatibility',
            s.agentCompatible == null ? '—' : t(s.agentCompatible ? 'Compatible' : 'Incompatible'),
          ],
          [
            'Agent update',
            s.agentUpdate == null ? '—' : t(s.agentUpdate ? 'Update available' : 'Up to date'),
          ],
          ['Last boot', dateTime(s.boot, zone)],
          ['Server time', dateTime(m.time, zone, 'date') + ' ' + dateTime(m.time, zone, 'time')],
          ['Time zone', sys.zone],
          ['Provider', s.provider || '—'],
        ]}
      />
    </div>
  )
}
export default function Details() {
  const { id } = useParams({ from: '/layout/servers/$id' })
  const focus = useSearch({ from: '/layout/servers/$id' })
  return <ServerDetails key={JSON.stringify([id, focus])} id={id} {...focus} />
}
function ServerDetails({ id, at, metric, resource }: Focus & { id: string }) {
  const navigate = useNavigate()
  const { rows, loading } = useRows(),
    t = useT(),
    prefs = usePreferences((s) => s.settings)
  const row = rows.find((r) => r.server.id === id)
  const initialTab: Tab =
    metric === 'service'
      ? 'Services'
      : metric === 'disk' || metric === 'inodes'
        ? 'Storage'
        : metric === 'traffic'
          ? 'Network'
          : 'Overview'
  const [tab, setTab] = useState<Tab>(initialTab)
  const normalRange = useRange((s) => s.range)
  const [incidentRange, setIncidentRange] = useState<Exclude<Range, 'live'>>('1h')
  const [opened] = useState(Date.now)
  const range = at ? incidentRange : normalRange
  const charts = tab !== 'Settings' && tab !== 'System' && tab !== 'Services'
  const end = at ? Math.min(opened, at + span[incidentRange] / 2) : undefined
  const [mount, chooseMount] = useState(initialTab === 'Storage' ? resource : undefined)
  const [network, chooseNetwork] = useState<string>()
  const drive = mount ?? row?.metric.drives[0]?.mount
  const nic = network ?? row?.metric.interfaces[0]?.name
  const scope =
    tab === 'Storage' && drive ? 'drive:' + drive : tab === 'Network' && nic ? 'net:' + nic : 'host'
  const history = useHistory(range, id, !!row && charts, end, scope)
  const ready = !!history.data
  useEffect(() => {
    if (!at || !ready) return
    const frame = requestAnimationFrame(() =>
      document.querySelector('.details .metric-chart')?.scrollIntoView({ block: 'start' }),
    )
    return () => cancelAnimationFrame(frame)
  }, [at, ready])
  function change(range: Range) {
    if (at && range !== 'live') setIncidentRange(range)
    else {
      useRange.setState({ range })
      if (at) void navigate({ to: '/servers/$id', params: { id }, search: {} })
    }
  }
  if (loading) return <Skeleton />
  if (!row)
    return (
      <Empty title={t('Server not found')}>
        <Link to="/servers">{t('Back to servers')}</Link>
      </Empty>
    )
  const { server: s, metric: m } = row
  const series = history.data?.find((item) => item.id === id)
  const props = {
    data: history.data ? (series?.points ?? []) : undefined,
    step: series?.step,
    stats: series?.stats,
    range,
    row,
    at,
    metric,
    resources: series?.resources,
  }
  return (
    <div className="stack details">
      <div className="title-row wrap">
        <div className="row wrap server-title">
          <Flag code={s.country} />
          <h1>{s.name}</h1>
          <StatusBadge status={s.status} />
        </div>
        <div className="row">
          <span className="muted text-xs">
            {t('Last report')} · <LastReport time={s.lastReportAt ?? m.time} />
          </span>
          <Button onClick={() => setTab('Settings')}>
            <Settings2 />
            {t('Settings')}
          </Button>
        </div>
      </div>
      <div className="row wrap metadata">
        <span className="mono">{masked(s.ip, prefs.privacy)}</span>
        {!prefs.privacy && (
          <IconButton label={t('Copy IP')} onClick={() => copy(s.ip)}>
            <Copy />
          </IconButton>
        )}
        <span>{[cityName(s.city, t), s.provider].filter(Boolean).join(' · ')}</span>
        {s.offlineAt && (
          <span className="danger">
            {t('No agent reports since')} · {dateTime(s.offlineAt, prefs)}
          </span>
        )}
        {m.system.agent && (
          <span>
            {t('Agent version')} · {m.system.agent}
          </span>
        )}
        {s.agentCompatible === false && <span className="danger">{t('Incompatible')}</span>}
        {s.agentUpdate && <span className="warning">{t('Update available')}</span>}
        {s.tags.map((tag) => (
          <span key={tag} className="tag">
            {tag}
          </span>
        ))}
      </div>
      {s.description && <p className="muted break-words">{s.description}</p>}
      <div className="tabs-row">
        <div className="tabs">
          {tabs.map((k) => (
            <button key={k} aria-pressed={tab === k} onClick={() => setTab(k)}>
              {t(k)}
            </button>
          ))}
        </div>
        {charts && <RangeSelector range={range} change={change} />}
      </div>
      {series?.resourcesTruncated && (tab === 'Storage' || tab === 'Network') && (
        <p className="notice warning" role="status">
          {t('Some devices are hidden. Select a shorter period to narrow the list.')}
        </p>
      )}
      {at && charts && (
        <div className="row wrap incident-chart">
          <span>
            {t('Incident time')} · {dateTime(at, prefs, 'date')} {dateTime(at, prefs, 'time')}
          </span>
          <Button size="sm" onClick={() => change('live')}>
            {t('Back to live data')}
          </Button>
        </div>
      )}
      {tab === 'Overview' && (
        <>
          {!at && <Stats row={row} />}
          <OverviewCharts {...props} />
        </>
      )}
      {tab === 'Network' && <Network {...props} resource={nic} choose={chooseNetwork} />}
      {tab === 'Storage' && <Storage {...props} resource={drive} choose={chooseMount} />}
      {tab === 'System' && <System row={row} />}
      {tab === 'Services' && <Services id={id} focus={metric === 'service' ? resource : undefined} />}
      {tab === 'Settings' && (
        <>
          <SetupHistory server={s} />
          <ServerForm key={s.id} server={s} />
        </>
      )}
    </div>
  )
}
