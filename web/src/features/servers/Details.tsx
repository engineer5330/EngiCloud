import { useState } from 'react'
import { SetupHistory } from '@/features/setup/Report'
import { Link, useParams } from '@tanstack/react-router'
import { Settings2, Copy, Cpu, MemoryStick, HardDrive, Clock } from 'lucide-react'
import { useRows, useHistory } from '@/hooks/data'
import { usePreferences } from '@/stores/preferences'
import { useT, cityName, type Key } from '@/locales'
import { Empty, IconButton, Skeleton, StatusBadge } from '@/components/ui'
import { Flag } from '@/components/ui/Flag'
import { Button } from '@/components/ui/button'
import { DataTable, Pairs } from '@/components/ui/DataTable'
import { Chart, NetworkChart, RangeSelector } from '@/components/charts/Chart'
import type { Range, Row, Sample } from '@/types'
import { masked, level } from '@/utils/metrics'
import { dateTime, duration, number, percent, scaled } from '@/utils/format'
import { copy } from '@/utils/actions'
import { ServerForm } from './forms'
import Network from './Network'

const tabs = ['Overview', 'Network', 'Storage', 'System', 'Settings'] as const
type Tab = (typeof tabs)[number]
type ChartsProps = { points?: Sample[]; range: Range }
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
function IO({ points, range }: ChartsProps) {
  const t = useT()
  return (
    <Chart
      title={t('Disk I/O')}
      range={range}
      data={points}
      metrics={[
        { key: 'read', color: 'memory', label: t('Read'), rate: true },
        { key: 'write', color: 'tx', label: t('Write'), rate: true },
      ]}
    />
  )
}
function Overview({ row, points, range }: ChartsProps & { row: Row }) {
  const t = useT()
  const single = (label: Key, key: keyof Sample, color: string, unit = '%') => (
    <Chart
      title={t(label)}
      range={range}
      data={points}
      metrics={[{ key, color, label: t(label), unit }]}
    />
  )
  return (
    <>
      <Stats row={row} />
      <div className="two-col detail-charts">
        {single('CPU usage', 'cpu', 'cpu')}
        {single('Memory usage', 'memory', 'memory')}
        <NetworkChart data={points} range={range} />
        <IO points={points} range={range} />
        {single('Load average', 'load', 'warning', '')}
        {single('Swap usage', 'swap', 'rx')}
      </div>
    </>
  )
}
function Storage({ row, points, range }: ChartsProps & { row: Row }) {
  const t = useT()
  return (
    <>
      <section className="panel section">
        <h2>{t('Disks')}</h2>
        <DataTable
          headers={[
            'Disk',
            'Mount point',
            'File system',
            'Capacity',
            'Used',
            'Free',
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
            number(d.capacity - d.used) + ' GB',
            scaled(d.read),
            scaled(d.write),
            d.iops,
          ])}
        />
      </section>
      <div className="two-col">
        <Chart
          title={t('Disk usage')}
          range={range}
          data={points}
          metrics={[{ key: 'disk', label: t('Used'), color: 'memory', unit: '%' }]}
        />
        <IO points={points} range={range} />
      </div>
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
          ['Agent version', sys.agent],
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
  const { rows, loading } = useRows(),
    t = useT(),
    prefs = usePreferences((s) => s.settings)
  const row = rows.find((r) => r.server.id === id)
  const [tab, setTab] = useState<Tab>('Overview'),
    [range, setRange] = useState<Range>('live')
  const charts = tab !== 'Settings' && tab !== 'System'
  const history = useHistory(range, id, !!row && charts)
  if (loading) return <Skeleton />
  if (!row)
    return (
      <Empty title={t('Server not found')}>
        <Link to="/servers">{t('Back to servers')}</Link>
      </Empty>
    )
  const { server: s, metric: m } = row
  const props = { points: history.data?.[0]?.points, range, row }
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
            {t(s.offlineAt ? 'Offline since' : 'Last updated')} ·{' '}
            {dateTime(m.time, prefs, s.offlineAt ? 'both' : 'time')}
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
        {charts && <RangeSelector range={range} change={setRange} />}
      </div>
      {tab === 'Overview' && <Overview {...props} />}
      {tab === 'Network' && <Network {...props} />}
      {tab === 'Storage' && <Storage {...props} />}
      {tab === 'System' && <System row={row} />}
      {tab === 'Settings' && (
        <>
          <SetupHistory server={s} />
          <ServerForm key={s.id} server={s} />
        </>
      )}
    </div>
  )
}
