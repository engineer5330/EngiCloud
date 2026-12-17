import { useEffect, useRef } from 'react'
import * as echarts from 'echarts/core'
import { LineChart } from 'echarts/charts'
import { GridComponent, TooltipComponent } from 'echarts/components'
import { CanvasRenderer } from 'echarts/renderers'
import { usePreferences } from '@/stores/preferences'
import { dateTime, number, scale } from '@/utils/format'
import type { Range, Sample } from '@/types'
import type { Line } from './Chart'
echarts.use([LineChart, GridComponent, TooltipComponent, CanvasRenderer])

export default function Plot({
  data,
  lines,
  range,
  theme,
}: {
  data: Sample[]
  lines: Line[]
  range: Range
  theme: string
}) {
  const element = useRef<HTMLDivElement>(null),
    chart = useRef<echarts.ECharts | null>(null)
  const prefs = usePreferences((s) => s.settings)
  useEffect(() => {
    const node = element.current!
    const instance = echarts.init(node, undefined, { renderer: 'canvas' })
    chart.current = instance
    const resize = new ResizeObserver(() => {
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
    const el = element.current!,
      instance = chart.current
    if (!instance) return
    const css = getComputedStyle(el)
    const color = (name: string) => css.getPropertyValue('--' + name).trim()
    const visible = lines.filter((l) => l.enabled)
    const peak = Math.max(...visible.flatMap((l) => data.map((p) => p[l.key])))
    const { factor, unit } = lines[0].rate
      ? scale(peak, prefs.units === 'bits' && lines[0].key === 'rx')
      : { factor: 1, unit: lines[0].unit ?? '' }
    const mobile = el.clientWidth < 500
    const step = Math.max(1, Math.ceil((data.length - 1) / (mobile ? 3 : 5)))
    const fmt = range === '7d' || range === '30d' ? 'day' : 'short'
    const animation = !window.matchMedia('(prefers-reduced-motion: reduce)').matches
    const fontFamily = 'Geist Mono Variable, monospace'
    const label = { color: color('axis'), fontFamily, fontSize: mobile ? 10 : 11, hideOverlap: true }
    const values = data.map(
      (p) =>
        dateTime(p.time, prefs, 'both') +
        (range === 'live' ? ':' + dateTime(p.time, prefs, 'time').slice(-2) : ''),
    )
    instance.setOption(
      {
        animation,
        animationDuration: 300,
        animationDurationUpdate: 420,
        animationEasingUpdate: 'linear',
        grid: {
          top: 12,
          bottom: 28,
          left: mobile ? 56 : 72,
          right: mobile ? 20 : 31,
          outerBoundsMode: 'none',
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
            lineStyle: { color: color('muted'), type: 'dashed' },
            label: { formatter: (p: { value: string | number }) => String(p.value) },
          },
          valueFormatter: (v: number) => number(v, 2) + ' ' + unit,
        },
        xAxis: {
          type: 'category',
          data: values,
          boundaryGap: false,
          axisLine: { show: false },
          axisTick: { show: false },
          axisLabel: {
            ...label,
            margin: 12,
            formatter: (_: string, i: number) => dateTime(data[i].time, prefs, fmt),
            interval: Math.max(step - 1, 0),
            showMaxLabel: true,
            showMinLabel: true,
            align: mobile ? undefined : 'center',
          },
        },
        yAxis: {
          type: 'value',
          min: 0,
          max: unit === '%' ? 100 : undefined,
          splitNumber: 4,
          interval: unit === '%' ? 25 : undefined,
          axisLabel: {
            ...label,
            margin: 12,
            formatter: (v: number) => number(v, 2) + (unit === '%' ? '%' : unit ? ' ' + unit : ''),
          },
          splitLine: { lineStyle: { color: color('grid'), type: [3, 4] } },
          axisPointer: { show: false },
        },
        series: visible.map((line) => {
          const stroke = color(line.color)
          return {
            name: line.label,
            id: line.key,
            type: 'line',
            data: data.map((p) => p[line.key] * factor),
            symbol: 'circle',
            symbolSize: 6,
            showSymbol: data.length === 1,
            smooth: 0.18,
            emphasis: { focus: 'none', scale: true },
            lineStyle: { width: 1.9, color: stroke },
            itemStyle: { color: stroke },
            areaStyle: {
              color: new echarts.graphic.LinearGradient(0, 0, 0, 1, [
                { offset: 0, color: stroke + '42' },
                { offset: 1, color: stroke + '03' },
              ]),
            },
          }
        }),
      },
      { replaceMerge: ['series'] },
    )
  }, [data, lines, prefs, range, theme])
  return <div className="plot" ref={element} />
}
