import { memo, useId } from 'react'
import type { Sample } from '@/types'
import { hasGap, reading } from '@/utils/metrics'

export const Spark = memo(function Spark({
  points,
  lines,
}: {
  points: Sample[]
  lines: [keyof Sample, string][]
}) {
  const id = useId()
  if (points.length < 2) return null
  const data = points.slice(-42)
  const start = data[0].time
  const span = data[data.length - 1].time - start || 1
  const step = Math.min(...data.slice(1).map((p, i) => p.time - data[i].time))
  const values = lines.flatMap(([key]) =>
    data.flatMap((p) => {
      const value = reading(p, key)
      return value == null ? [] : [p.min?.[key] ?? value, p.max?.[key] ?? value]
    }),
  )
  if (!values.length) return null
  const min = lines.length > 1 ? 0 : Math.min(...values)
  const scale = Math.max(...values) - min || 1
  const y = (v: number) => (33 - ((v - min) * 30) / scale).toFixed(1)
  const series = lines.map(([key, color], i) => {
    let path = '',
      fill = '',
      spikes = ''
    let lastX = '',
      initialX = ''
    const close = () => {
      if (initialX) fill += ' L' + lastX + ' 40 H' + initialX + ' Z'
      initialX = ''
    }
    data.forEach((p, j) => {
      const v = reading(p, key)
      if (v === null || (j && hasGap(data[j - 1], p, step))) close()
      if (v === null) return
      const x = (((p.time - start) * 110) / span).toFixed(1)
      const coords = (initialX ? ' L' : ' M') + x + ',' + y(v)
      if (!initialX) initialX = x
      lastX = x
      path += coords
      fill += coords
      if (p.max?.[key] != null && p.min?.[key] != null)
        spikes += ' M' + x + ',' + y(p.min[key]) + ' V' + y(p.max[key])
    })
    close()
    return (
      <g key={key} style={{ color }}>
        <defs>
          <linearGradient x1="0" x2="0" y1="0" y2="1" id={id + i}>
            <stop offset="0%" stopColor="currentColor" stopOpacity=".25" />
            <stop offset="100%" stopColor="currentColor" stopOpacity=".01" />
          </linearGradient>
        </defs>
        <path d={fill} fill={'url(#' + id + i + ')'} />
        <path
          d={path + spikes}
          stroke="currentColor"
          strokeWidth="1.5"
          vectorEffect="non-scaling-stroke"
          strokeLinejoin="round"
          fill="none"
        />
      </g>
    )
  })
  return (
    <svg className="spark" viewBox="0 0 110 40" preserveAspectRatio="none" aria-hidden>
      {series}
    </svg>
  )
})
