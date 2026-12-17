import { memo, useId } from 'react'
import type { Sample } from '@/types'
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
  const series = lines.map(([key, color], i) => {
    const values = data.map((p) => p[key]),
      max = Math.max(...values),
      min = lines.length > 1 ? 0 : Math.min(...values)
    const span = (lines.length > 1 ? Math.max(...data.map((p) => p[lines[0][0]]), max) : max) - min || 1
    const coords = values.map(
      (v, index) =>
        ((index * 110) / (values.length - 1)).toFixed(1) +
        ',' +
        (33 - ((v - min) * 30) / span).toFixed(1),
    )
    const path = 'M' + coords.join(' L')
    return (
      <g key={key} style={{ color }}>
        <defs>
          <linearGradient x1="0" x2="0" y1="0" y2="1" id={id + i}>
            <stop offset="0%" stopColor="currentColor" stopOpacity=".25" />
            <stop offset="100%" stopColor="currentColor" stopOpacity=".01" />
          </linearGradient>
        </defs>
        <path d={path + ' L110 40 H0 Z'} fill={'url(#' + id + i + ')'} />
        <path
          d={path}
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
