import { lazy, Suspense, useState, useRef, useEffect } from 'react'
import { ArrowDown, ArrowUp } from 'lucide-react'
import { ranges, type Sample, type Range } from '@/types'
import { rangeNames, useT } from '@/locales'
import { useSetting } from '@/stores/preferences'
import { number, scaled } from '@/utils/format'
import { Skeleton, Segments } from '@/components/ui'
import { useTheme } from '@/hooks/theme'

const Plot = lazy(() => import('./Plot'))
export type Line = {
  key: keyof Sample
  label: string
  color: string
  enabled: boolean
  rate?: boolean
  unit?: string
}
type MetricLine = Omit<Line, 'enabled'>
export function RangeSelector({ range, change }: { range: Range; change: (next: Range) => void }) {
  const t = useT()
  return <Segments options={ranges} value={range} onChange={change} label={(r) => t(rangeNames[r])} />
}
export function Chart({
  data,
  title,
  metrics,
  range,
  change,
}: {
  data?: Sample[]
  title: string
  metrics: MetricLine[]
  range: Range
  change?: (range: Range) => void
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
  const last = data?.at(-1)
  const lines = metrics.map((m) => ({ ...m, enabled: !hidden.includes(m.key) }))
  function toggle(line: Line) {
    if (!line.enabled) hide(hidden.filter((k) => k !== line.key))
    else if (lines.length - hidden.length > 1) hide([...hidden, line.key])
    else hide(lines.filter((l) => l.key === line.key).map((l) => l.key))
  }
  return (
    <section ref={ref} className={'panel chart ' + (change ? 'main-chart' : '')} aria-label={title}>
      <div className="chart-head">
        <h2>{title}</h2>
        {change && <RangeSelector range={range} change={change} />}
      </div>
      <div className="legends">
        {lines.map((l) => {
          const style = { color: 'var(--' + l.color + ')' }
          const value = last
            ? l.rate
              ? scaled(last[l.key], bits && (l.key === 'rx' || l.key === 'tx'))
              : number(last[l.key]) + (l.unit ?? '')
            : '—'
          return lines.length === 1 ? (
            <span key={l.key} className="mono" style={style}>
              {value}
            </span>
          ) : (
            <button key={l.key} aria-pressed={l.enabled} onClick={() => toggle(l)}>
              {l.key === 'rx' ? (
                <ArrowDown style={style} />
              ) : l.key === 'tx' ? (
                <ArrowUp style={style} />
              ) : (
                <i className="dot" style={style} />
              )}
              {l.label} <b className="mono">{value}</b>
            </button>
          )
        })}
      </div>
      {!data ? (
        <Skeleton height={185} />
      ) : data.length === 0 ? (
        <div className="plot flex items-center justify-center muted">{t('No data')}</div>
      ) : visible ? (
        <Suspense fallback={<Skeleton height={185} />}>
          <Plot data={data} lines={lines} range={range} theme={theme} />
        </Suspense>
      ) : (
        <div className="plot" />
      )}
    </section>
  )
}
export function NetworkChart({
  data,
  range,
  change,
}: {
  data?: Sample[]
  range: Range
  change?: (r: Range) => void
}) {
  const t = useT()
  return (
    <Chart
      data={data}
      title={t('Network activity')}
      range={range}
      change={change}
      metrics={[
        { key: 'rx', label: t('Download'), color: 'rx', rate: true },
        { key: 'tx', label: t('Upload'), color: 'tx', rate: true },
      ]}
    />
  )
}
