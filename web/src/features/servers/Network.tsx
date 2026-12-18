import { useState } from 'react'
import { AccessRules } from '@/features/setup/Report'
import { toast } from 'sonner'
import { useT, type Key } from '@/locales'
import { useTraffic, refresh } from '@/hooks/data'
import { usePreferences } from '@/stores/preferences'
import { NetworkChart } from '@/components/charts/Chart'
import { DataTable } from '@/components/ui/DataTable'
import { Skeleton, Submit } from '@/components/ui'
import { QuotaFields } from './forms'
import { level, total, masked } from '@/utils/metrics'
import { bytes, dateTime, number, scaled } from '@/utils/format'
import { projection } from '@/utils/quota'
import { services } from '@/services/api'
import { reportError } from '@/utils/actions'
import type { Row, Sample, Range, Server } from '@/types'

const periods = [
  ['today', 'Today'],
  ['yesterday', 'Yesterday'],
  ['week', 'Last 7 days'],
  ['month', 'This month'],
  ['lastMonth', 'Last month'],
] as const satisfies readonly (readonly [string, Key])[]
function Traffic({ server, now }: { server: Server; now: number }) {
  const t = useT(),
    prefs = usePreferences((s) => s.settings)
  const { data } = useTraffic(server.id)
  const [quota, set] = useState(server.quota)
  if (!data) return <Skeleton />
  const { used, percent, estimate } = projection(data, server.quota, now, server.since)
  return (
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
          <span className="ml-auto">
            {t('Forecast')} · {bytes(estimate)}
          </span>
        </div>
        <div>
          <div className="row justify-between mono">
            <span>
              {bytes(used)} / {bytes(server.quota.gb * 1000)}
            </span>
            <span>{number(percent)}%</span>
          </div>
          <div className={'rail quota ' + level(percent)}>
            <i style={{ width: Math.min(percent, 100) + '%' }} />
          </div>
        </div>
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
  )
}
export default function Network({ row, points, range }: { row: Row; points?: Sample[]; range: Range }) {
  const t = useT(),
    prefs = usePreferences((s) => s.settings)
  const { server, metric: m } = row
  return (
    <div className="stack">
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
      <NetworkChart data={points} range={range} />
      <section className="panel section">
        <h2>{t('Network interfaces')}</h2>
        <DataTable
          headers={['Interface', 'IP address', 'Connections', 'Errors']}
          rows={m.interfaces.map((n) => [n.name, masked(n.ip, prefs.privacy), n.connections, n.errors])}
        />
      </section>
      <Traffic server={server} now={m.time} />
      <AccessRules server={server} />
    </div>
  )
}
