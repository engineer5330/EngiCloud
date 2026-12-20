import { useEffect, useRef, useState } from 'react'
import * as echarts from 'echarts/core'
import { BarChart, LineChart } from 'echarts/charts'
import { GridComponent, MarkLineComponent, TooltipComponent } from 'echarts/components'
import { CanvasRenderer } from 'echarts/renderers'
import { usePreferences } from '@/stores/preferences'
import { dateTime, number } from '@/utils/format'
import { rangeSpan, type Range } from '@/types'
import type { Line } from './Chart'
echarts.use([BarChart, LineChart, GridComponent, MarkLineComponent, TooltipComponent, CanvasRenderer])

export default function Plot({
  lines,
  range,
  theme,
  factor,
  unit,
  daily,
  at,
}: {
  lines: Line[]
  range: Range | '90d'
  theme: string
  unit: string
  factor: number
  daily?: boolean
  at?: number
}) {
  const element = useRef<HTMLDivElement>(null),
    chart = useRef<echarts.ECharts | null>(null)
  const [mobile, setMobile] = useState(false)
  const prefs = usePreferences((s) => s.settings)
  useEffect(() => {
    const node = element.current!
    const instance = echarts.init(node, undefined, { renderer: 'canvas' })
    chart.current = instance
    const resize = new ResizeObserver(() => {
      setMobile(node.clientWidth < 500)
      instance.resize({ animation: { duration: 0 } })
    })
    resize.observe(node)
    return () => {
      resize.disconnect()
      instance.dispose()
      chart.current = null
    }
  }, [])
  useEffect(() => {
    const instance = chart.current
    if (!instance) return
    const css = getComputedStyle(element.current!)
    const color = (name: string) => css.getPropertyValue('--' + name).trim()
    const fmt =
      !daily && lines[0].data.length > 1 && lines[0].data.at(-1)![0] - lines[0].data[0][0] < 300000
        ? 'time'
        : range === '7d' || range === '30d' || range === '90d'
          ? 'day'
          : 'short'
    const animation = !window.matchMedia('(prefers-reduced-motion: reduce)').matches
    const fontFamily = 'Geist Mono Variable, monospace'
    const label = { color: color('axis'), fontFamily, fontSize: mobile ? 10 : 11, hideOverlap: true }
    const format = (v: number) => number(v * factor, 2) + (unit === '%' ? '%' : unit ? ' ' + unit : '')
    const times = lines[0].data.map(([time]) => time)
    const axisLabel = {
      ...label,
      margin: 12,
      formatter: (time: number | string) => dateTime(Number(time), prefs, fmt),
    }
    const single = times.length === 1 ? Math.max(at ?? 0, times[0]) : undefined
    const dates = daily
      ? { type: 'category', data: times.map(String) }
      : {
          type: 'time',
          splitNumber: mobile ? 3 : 5,
          min:
            single !== undefined
              ? single - rangeSpan[range]
              : at === undefined
                ? undefined
                : Math.min(at, times[0]),
          max:
            single !== undefined
              ? single
              : at === undefined
                ? undefined
                : Math.max(at, times[times.length - 1]),
        }
    instance.setOption(
      {
        animation,
        animationDuration: 250,
        animationDurationUpdate: 0,
        grid: {
          top: 12,
          bottom: 28,
          left: mobile ? 57 : 72,
          right: mobile ? 18 : 25,
        },
        tooltip: {
          trigger: 'axis',
          confine: true,
          renderMode: 'richText',
          backgroundColor: color('floating'),
          borderColor: color('line'),
          borderWidth: 1,
          padding: 10,
          textStyle: { color: color('text'), fontFamily, fontSize: 11 },
          axisPointer: {
            type: 'line',
            snap: true,
            lineStyle: { color: color('muted'), type: 'dashed' },
            label: {
              formatter: ({ value }: { value: number | string }) => {
                const time = Number(value)
                return daily
                  ? dateTime(time, prefs, 'date')
                  : dateTime(time, prefs, 'date') + ' ' + dateTime(time, prefs, 'time')
              },
            },
          },
          valueFormatter: (v: number | null) => (v == null || !Number.isFinite(v) ? '—' : format(v)),
        },
        xAxis: {
          ...dates,
          axisLine: { show: false },
          axisTick: { show: false },
          axisLabel,
        },
        yAxis: {
          type: 'value',
          min: 0,
          max: unit === '%' ? 100 : undefined,
          splitNumber: 4,
          interval: unit === '%' ? 25 : undefined,
          axisLabel: { ...label, margin: 8, formatter: format },
          splitLine: { lineStyle: { color: color('grid'), type: [3, 4] } },
          axisPointer: { show: false },
        },
        series: lines
          .map((line, i) => {
            const stroke = color(line.color)
            const series = {
              name: line.label,
              id: line.key,
              itemStyle: { color: stroke },
            }
            if (daily) return [{ ...series, type: 'bar', data: line.data.map(([, v]) => v) }]
            const curve = {
              ...series,
              type: 'line',
              data: line.data,
              connectNulls: false,
              symbol: 'circle',
              symbolSize: (_: unknown, { dataIndex: j }: { dataIndex: number }) =>
                line.data[j - 1]?.[1] == null && line.data[j + 1]?.[1] == null ? 5 : 0,
              lineStyle: { width: 1.9, color: stroke },
              areaStyle: {
                color: new echarts.graphic.LinearGradient(0, 0, 0, 1, [
                  { offset: 0, color: stroke + '32' },
                  { offset: 1, color: stroke + '03' },
                ]),
              },
              markLine:
                i || !at
                  ? undefined
                  : {
                      symbol: 'none',
                      label: { show: false },
                      lineStyle: { color: color('warning'), type: 'dashed' },
                      data: [{ xAxis: at }],
                    },
            }
            // Each bucket's min and max form an independent vertical whisker.
            return line.spikes.length
              ? [
                  curve,
                  {
                    type: 'line',
                    id: line.key + ':extrema',
                    data: line.spikes,
                    connectNulls: false,
                    showSymbol: false,
                    silent: true,
                    tooltip: { show: false },
                    lineStyle: { color: stroke, width: 1.6, opacity: 0.55 },
                  },
                ]
              : [curve]
          })
          .flat(),
      },
      { replaceMerge: ['series'] },
    )
  }, [lines, prefs, range, theme, mobile, factor, unit, daily, at])
  return <div className="plot" ref={element} />
}
