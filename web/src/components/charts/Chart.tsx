import { lazy, Suspense, useState, useRef, useEffect } from 'react'
import { ArrowDown, ArrowUp } from 'lucide-react'
import { ranges, type Range, type Series } from '@/types'
import { rangeNames, useT } from '@/locales'
import { useSetting } from '@/stores/preferences'
import { number, scale, scaled } from '@/utils/format'
import { metricSeries, type ChartPoint } from '@/utils/metrics'
import { Skeleton, Segments } from '@/components/ui'
import { useTheme } from '@/hooks/theme'
import '@/app/charts.css'

const Plot = lazy(() => import('./Plot'))
export type MetricLine = {
  key: string
  label: string
  color: string
  unit?: '%' | 'GB' | 'B' | 'MB' | 'MB/s' | 'ms'
  network?: boolean
}
export type Line = MetricLine & ReturnType<typeof metricSeries> & { enabled: boolean }
export type ChartData = {
  data?: ChartPoint[]
  range: Range | '90d'
  stats?: Series['stats']
  step?: number
  at?: number
}
export function RangeSelector({ range, change }: { range: Range; change: (next: Range) => void }) {
  const t = useT()
  return <Segments options={ranges} value={range} onChange={change} label={(r) => t(rangeNames[r])} />
}
function units(line: MetricLine, peak: number, bits: boolean) {
  if (line.unit === 'MB/s') return scale(peak, !!line.network && bits)
  if (line.unit === 'MB') return scale(peak, false, false)
  if (line.unit === 'B') {
    const { factor, unit } = scale(peak / 1e6, false, false)
    return { factor: factor / 1e6, unit }
  }
  return { factor: 1, unit: line.unit ?? '' }
}

export function Chart({
  data,
  title,
  metrics,
  range,
  change,
  stats,
  step,
  at,
  daily,
}: ChartData & {
  title: string
  metrics: MetricLine[]
  change?: (range: Range) => void
  daily?: boolean
}) {
  const t = useT()
  const [hidden, hide] = useState<string[]>([])
  const [visible, setVisible] = useState(false)
  const ref = useRef<HTMLElement>(null)
  const theme = useTheme()
  const bits = useSetting('units') === 'bits'
  useEffect(() => {
    const observer = new IntersectionObserver((entries) => setVisible(entries[0].isIntersecting))
    observer.observe(ref.current!)
    return () => observer.disconnect()
  }, [])
  const lines = metrics.map((m) => ({
    ...m,
    ...metricSeries(data ?? [], m.key, step, stats?.[m.key]),
    enabled: !hidden.includes(m.key),
  }))
  const available = lines.some((l) => l.summary)
  const peak = Math.max(...lines.map((l) => l.summary?.max ?? 0))
  const { factor, unit } = units(lines[0], peak, bits)
  const format = (n: number | null | undefined) => (n == null ? '—' : number(n * factor, 2))
  const toggle = (line: Line) => {
    if (!line.enabled) hide(hidden.filter((k) => k !== line.key))
    else if (lines.filter((l) => l.enabled).length > 1) hide([...hidden, line.key])
    else hide(lines.length > 1 ? [line.key] : [])
  }
  return (
    <section
      ref={ref}
      className={'panel chart ' + (change ? 'main-chart' : 'metric-chart')}
      aria-label={title}
    >
      <div className="chart-head">
        <h2>{title}</h2>
        {change && range !== '90d' && <RangeSelector range={range} change={change} />}
      </div>
      {change && (
        <div className="legends">
          {lines.map((l) => {
            const Icon = l.key === 'rx' ? ArrowDown : ArrowUp
            return (
              <button key={l.key} aria-pressed={l.enabled} onClick={() => toggle(l)}>
                <Icon style={{ color: 'var(--' + l.color + ')' }} />
                {l.label} <b className="mono">{l.latest == null ? '—' : scaled(l.latest, bits)}</b>
              </button>
            )
          })}
        </div>
      )}
      {!data ? (
        <Skeleton height={185} />
      ) : !available ? (
        <div className="plot flex items-center justify-center muted">{t('No data')}</div>
      ) : visible ? (
        <Suspense fallback={<Skeleton height={185} />}>
          <Plot
            lines={lines.filter((l) => l.enabled)}
            range={range}
            theme={theme}
            unit={unit}
            factor={factor}
            daily={daily}
            at={at}
          />
        </Suspense>
      ) : (
        <div className="plot" />
      )}
      {!change && available && (
        <table className="metric-stats">
          <thead>
            <tr>
              <th scope="col">{unit}</th>
              <th scope="col">{t('Latest')}</th>
              <th scope="col">{t('Min')}</th>
              <th scope="col">{t('Avg')}</th>
              <th scope="col">{t('Max')}</th>
            </tr>
          </thead>
          <tbody>
            {lines.map((l) => {
              const name = (
                <>
                  <i className="dot" style={{ color: 'var(--' + l.color + ')' }} />
                  {l.label}
                </>
              )
              return (
                <tr key={l.key}>
                  <th scope="row">
                    {lines.length > 1 ? (
                      <button aria-pressed={l.enabled} onClick={() => toggle(l)}>
                        {name}
                      </button>
                    ) : (
                      <span>{name}</span>
                    )}
                  </th>
                  <td>{format(l.latest)}</td>
                  <td>{format(l.summary?.min)}</td>
                  <td>{format(l.summary?.avg)}</td>
                  <td>{format(l.summary?.max)}</td>
                </tr>
              )
            })}
          </tbody>
        </table>
      )}
    </section>
  )
}

export function NetworkChart(props: ChartData & { change?: (r: Range) => void }) {
  const t = useT()
  return (
    <Chart
      {...props}
      title={t('Network activity')}
      metrics={[
        { key: 'rx', label: t('Download'), color: 'rx', unit: 'MB/s', network: true },
        { key: 'tx', label: t('Upload'), color: 'tx', unit: 'MB/s', network: true },
      ]}
    />
  )
}
