import { useState, type ReactNode } from 'react'
import {
  ArrowDown,
  ArrowUp,
  Cpu,
  HardDrive,
  RefreshCw,
  Server,
  ArrowDownUp,
  type LucideIcon,
} from 'lucide-react'
import { useT } from '@/locales'
import { useHistory, useRows, useMetrics, refresh } from '@/hooks/data'
import { aggregate, summarize, total } from '@/utils/metrics'
import { dateTime, number, percent, bytes } from '@/utils/format'
import { Health, Visibility, Recent, Response } from './Availability'
import { useSetting, usePreferences } from '@/stores/preferences'
import { Spark } from '@/components/charts/Spark'
import { NetworkChart } from '@/components/charts/Chart'
import { IconButton, Skeleton, Tip } from '@/components/ui'
import { ServerList, AddButton } from '@/features/servers/ServerList'
import type { Range } from '@/types'

function Widget({
  title,
  icon: Icon,
  value,
  visual,
  children,
}: {
  title: string
  icon: LucideIcon
  value: ReactNode
  visual?: ReactNode
  children: ReactNode
}) {
  return (
    <article className="widget panel">
      <h3>
        <Icon />
        {title}
      </h3>
      <div className="widget-body">
        <div className="value">{value}</div>
        {visual}
      </div>
      <div className="foot">{children}</div>
    </article>
  )
}
function Summary() {
  const t = useT(),
    { rows, loading } = useRows()
  const history = useHistory('live')
  const s = summarize(rows),
    points = aggregate(history.data ?? [], rows)
  if (loading) return <Skeleton height={135} />
  const [amount, unit] = bytes(total(s.month)).split(' ')
  return (
    <div className="widgets">
      <Widget
        icon={Server}
        title={t('Servers')}
        value={
          <>
            {s.count}
            <small> / {rows.length}</small>
          </>
        }
        visual={
          <div className="server-bars">
            {rows.slice(0, 12).map(({ server }) => (
              <Tip key={server.id} text={server.name}>
                <i className={server.offlineAt ? 'danger' : 'success'} />
              </Tip>
            ))}
          </div>
        }
      >
        <span>
          <i className="dot success" />
          {s.count} {t('Online')}
        </span>
        <span>
          <i className="dot danger" />
          {s.offline} {t('No reports')}
        </span>
      </Widget>
      <Widget
        icon={Cpu}
        title={t('CPU usage')}
        value={percent(s.cpu)}
        visual={<Spark lines={[['cpu', 'var(--cpu)']]} points={points} />}
      >
        {s.delta == null ? (
          <span>—</span>
        ) : (
          <span className={s.delta > 0 ? 'warning' : 'success'}>
            {s.delta > 0 ? <ArrowUp /> : s.delta < 0 ? <ArrowDown /> : null}
            {percent(Math.abs(s.delta))}
          </span>
        )}
        {t('vs last minute')}
      </Widget>
      <Widget
        icon={HardDrive}
        title={t('Memory usage')}
        value={percent(s.memory)}
        visual={<Spark lines={[['memory', 'var(--memory)']]} points={points} />}
      >
        <span>
          {number(s.used)} GB / {number(s.ram)} GB
        </span>
      </Widget>
      <Widget
        icon={ArrowDownUp}
        title={t('Monthly traffic')}
        value={
          <>
            {amount} <small>{unit}</small>
          </>
        }
        visual={
          <Spark
            lines={[
              ['rx', 'var(--rx)'],
              ['tx', 'var(--tx)'],
            ]}
            points={points}
          />
        }
      >
        <Tip text={t('Download') + ' · ' + t('This month')}>
          <span>
            <ArrowDown className="rx" />
            {bytes(s.month.rx)}
          </span>
        </Tip>
        <Tip text={t('Upload') + ' · ' + t('This month')}>
          <span>
            <ArrowUp className="tx" />
            {bytes(s.month.tx)}
          </span>
        </Tip>
      </Widget>
    </div>
  )
}
function Network() {
  const [range, set] = useState<Range>('live')
  const { rows } = useRows()
  const { data } = useHistory(range)
  return <NetworkChart data={data && aggregate(data, rows)} range={range} change={set} />
}
function Updated() {
  const t = useT(),
    prefs = usePreferences((s) => s.settings)
  const query = useMetrics()
  const time = Math.max(0, ...(query.data ?? []).map((s) => s.time))
  return (
    <div className="updated">
      {time > 0 && (
        <span>
          {t('Last updated')} <span className="mono">{dateTime(time, prefs, 'time')}</span>
        </span>
      )}
      <IconButton label={t('Refresh')} onClick={() => refresh()}>
        <RefreshCw className={query.isFetching ? 'animate-spin' : ''} />
      </IconButton>
    </div>
  )
}
export default function Overview() {
  const hidden = useSetting('overviewHidden')
  const recent = !hidden.includes('recent'),
    response = !hidden.includes('response')
  const t = useT()
  return (
    <div className="overview">
      <div className="title-row">
        <h1>{t('Overview')}</h1>
        <div className="row">
          <Updated />
          <Visibility />
          <AddButton />
        </div>
      </div>
      <Health />
      {!hidden.includes('summary') && <Summary />}
      {!hidden.includes('network') && <Network />}
      {!hidden.includes('servers') && <ServerList />}
      {(recent || response) && (
        <div className={recent && response ? 'two-col' : 'stack'}>
          {recent && <Recent />}
          {response && <Response />}
        </div>
      )}
    </div>
  )
}
