import { useT } from '@/locales'
import { Chart, type MetricLine } from '@/components/charts/Chart'
import type { MonitorHistory, MonitorRange } from '@/services/api/monitors'
import { reason } from './model'

type Props = { history: MonitorHistory; range: MonitorRange; at?: number }
const colors = ['rx', 'warning', 'memory', 'danger', 'tx', 'cpu']
const metric = (key: string, label: string, index: number, unit?: MetricLine['unit']): MetricLine => ({
  key,
  label,
  color: colors[index % colors.length],
  unit,
})
export function ResponseChart({
  history,
  range,
  at,
}: {
  history?: MonitorHistory
  range: MonitorRange
  at?: number
}) {
  const t = useT()
  const metrics = [
    metric('min', t('Min'), 2, 'ms'),
    metric('avg', t('Avg'), 0, 'ms'),
    metric('max', t('Max'), 1, 'ms'),
  ]
  const data = history?.points.map(({ time, min, avg, max }) => ({
    time,
    extra: { min: min ?? NaN, avg: avg ?? NaN, max: max ?? NaN },
  }))
  return <Chart title={t('Response time')} metrics={metrics} data={data} range={range} at={at} />
}
export function ResponseDetails({ history, range, at }: Props) {
  const t = useT()
  const data = history.points.map(({ time, p50, p95, p99, success }) => ({
    time,
    extra: { p50: p50 ?? NaN, p95: p95 ?? NaN, p99: p99 ?? NaN, success: success ?? NaN },
  }))
  const lines = ['p50', 'p95', 'p99'].map((k, i) => metric(k, k.toUpperCase(), i, 'ms'))
  function categories(key: 'codes' | 'errors') {
    const counts = Object.entries(history.stats[key]).sort((a, b) => b[1] - a[1])
    if (!counts.length) return null
    const metrics = counts.map(([name], i) =>
      metric(name, key === 'codes' ? 'HTTP ' + name : reason(name, t), i),
    )
    const data = history.points.map((point) => ({
      time: point.time,
      extra: Object.fromEntries(
        counts.map(([name]) => [name, point[key][name] ?? (point.success == null ? NaN : 0)]),
      ),
    }))
    return (
      <Chart
        title={t(key === 'codes' ? 'HTTP codes' : 'Errors by type')}
        range={range}
        metrics={metrics}
        data={data}
        at={at}
      />
    )
  }
  return (
    <div className="two-col">
      <ResponseChart history={history} range={range} at={at} />
      <Chart title={t('Response percentiles')} range={range} metrics={lines} data={data} at={at} />
      <Chart
        title={t('Successful checks')}
        range={range}
        metrics={[metric('success', t('Success'), 2, '%')]}
        data={data}
        at={at}
      />
      {categories('errors')}
      {categories('codes')}
    </div>
  )
}
