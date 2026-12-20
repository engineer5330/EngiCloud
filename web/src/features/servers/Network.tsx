import { useState } from 'react'
import { AccessRules } from '@/features/setup/Report'
import { toast } from 'sonner'
import { useT, type Key } from '@/locales'
import { useTraffic, refresh } from '@/hooks/data'
import { usePreferences } from '@/stores/preferences'
import { Chart, NetworkChart } from '@/components/charts/Chart'
import { DataTable } from '@/components/ui/DataTable'
import { Skeleton, Submit } from '@/components/ui'
import { QuotaFields } from './forms'
import { level, total, masked } from '@/utils/metrics'
import { bytes, dateTime, number, scaled } from '@/utils/format'
import { projection } from '@/utils/quota'
import { services } from '@/services/api'
import { reportError } from '@/utils/actions'
import { ResourceCharts, type DeviceProps } from './MetricCharts'
import type { Server } from '@/types'

const periods = [
  ['today', 'Today'],
  ['yesterday', 'Yesterday'],
  ['week', 'Last 7 days'],
  ['month', 'This month'],
  ['lastMonth', 'Last month'],
] as const satisfies readonly (readonly [string, Key])[]
function Traffic({ server }: { server: Server }) {
  const t = useT(),
    prefs = usePreferences((s) => s.settings)
  const { data, dataUpdatedAt } = useTraffic(server.id)
  const [quota, set] = useState(server.quota)
  if (!data) return <Skeleton />
  const { used, percent, estimate, remaining, perDay, dailyBudget, exhaustedAt } = projection(
    data,
    server.quota,
    dataUpdatedAt,
    server.since,
  )
  const prediction =
    remaining === 0
      ? t('Limit reached')
      : !perDay || server.offlineAt
        ? '—'
        : exhaustedAt
          ? dateTime(exhaustedAt, prefs)
          : t('Within limit until reset')
  const figures = [
    [t('Remaining'), bytes(remaining)],
    [t('Daily budget until reset'), dailyBudget == null ? '—' : bytes(dailyBudget)],
    [t('Daily average'), perDay == null ? '—' : bytes(perDay)],
    [t('Forecast'), estimate == null || server.offlineAt ? '—' : bytes(estimate)],
    [t('Estimated limit date'), prediction],
  ]
  return (
    <>
      <Chart
        data={data.daily ?? []}
        title={t('Daily traffic') + ' · ' + t('Last 30 days')}
        range="30d"
        metrics={[
          { key: 'rx', label: t('Download'), color: 'rx', unit: 'MB' },
          { key: 'tx', label: t('Upload'), color: 'tx', unit: 'MB' },
        ]}
        daily
      />
      <div className="two-col traffic">
        <section className="panel section">
          <h2>{t('Traffic history')}</h2>
          <DataTable
            headers={['Period', 'Download', 'Upload', 'Total']}
            rows={periods.map(([key, label]) => [
              t(label),
              bytes(data[key].rx),
              bytes(data[key].tx),
              bytes(total(data[key])),
            ])}
          />
        </section>
        <section className="panel padded stack">
          <h2>{t('Traffic limit')}</h2>
          <div className="row wrap muted text-xs">
            <span>
              {dateTime(data.from, prefs, 'date')} – {dateTime(data.until, prefs, 'date')}
            </span>
          </div>
          <div>
            <div className="row wrap justify-between mono">
              <span>
                {bytes(used)} / {bytes(server.quota.gb * 1000)}
              </span>
              <span>{number(percent)}%</span>
            </div>
            <div className={'rail quota ' + level(percent)}>
              <i style={{ width: Math.min(percent, 100) + '%' }} />
            </div>
          </div>
          <dl className="quota-figures">
            {figures.map(([label, value]) => (
              <div key={label}>
                <dt>{label}</dt>
                <dd>{value}</dd>
              </div>
            ))}
          </dl>
          <form
            className="stack"
            onSubmit={async (e) => {
              e.preventDefault()
              try {
                await services.servers.update(server.id, { ...server, quota })
                await refresh()
                toast.success(t('Changes saved'))
              } catch {
                reportError()
              }
            }}
          >
            <QuotaFields quota={quota} onChange={set} />
            <div className="flex justify-end">
              <Submit>{t('Save changes')}</Submit>
            </div>
          </form>
        </section>
      </div>
    </>
  )
}
export default function Network({ row, ...chart }: DeviceProps) {
  const t = useT(),
    prefs = usePreferences((s) => s.settings)
  const { server, metric: m } = row
  return (
    <div className="stack">
      {!chart.at && (
        <div className="two-col">
          {(['rx', 'tx'] as const).map((k) => (
            <div key={k} className="panel padded stack">
              <h3>{t(k === 'rx' ? 'Download' : 'Upload')}</h3>
              <div className={'value ' + k}>
                {server.offlineAt ? '—' : scaled(m[k], prefs.units === 'bits')}
              </div>
            </div>
          ))}
        </div>
      )}
      <NetworkChart {...chart} />
      <section className="panel section">
        <h2>{t('Network interfaces')}</h2>
        {!m.interfaces.length ? (
          <p className="muted padded">{t('No data')}</p>
        ) : (
          <DataTable
            headers={[
              'Interface',
              'IP address',
              'Included in traffic',
              'Download',
              'Upload',
              'Connections',
              'Errors',
              'Dropped',
            ]}
            rows={m.interfaces.map((n) => [
              n.name,
              n.ip ? masked(n.ip, prefs.privacy) : '—',
              n.counted == null ? '—' : t(n.counted ? 'Included' : 'Excluded'),
              n.rx == null ? '—' : scaled(n.rx, prefs.units === 'bits'),
              n.tx == null ? '—' : scaled(n.tx, prefs.units === 'bits'),
              n.connections,
              n.errors,
              n.dropped ?? '—',
            ])}
          />
        )}
      </section>
      <ResourceCharts kind="net" row={row} {...chart} />
      <Traffic server={server} />
      <AccessRules server={server} />
    </div>
  )
}
