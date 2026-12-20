import { useEffect } from 'react'
import { Chart, type MetricLine, type ChartData } from '@/components/charts/Chart'
import { Select } from '@/components/ui'
import { useT, type Key } from '@/locales'
import type { Row } from '@/types'

type DetailProps = ChartData & { row: Row; metric?: string }
export type DeviceProps = DetailProps & {
  resource?: string
  resources?: string[]
  choose: (name: string) => void
}
type Plot = {
  title: Key
  unit?: MetricLine['unit']
  lines: [key: string, label: Key, color?: string][]
  network?: boolean
  focus?: string
}
const colors = ['rx', 'tx', 'memory', 'warning', 'danger', 'success']
const io: Plot = {
  title: 'Disk I/O',
  unit: 'MB/s',
  lines: [
    ['read', 'Read', 'memory'],
    ['write', 'Write'],
  ],
}
const overview: Plot[] = [
  { title: 'CPU usage', focus: 'cpu', unit: '%', lines: [['cpu', 'CPU', 'cpu']] },
  { title: 'Memory usage', focus: 'memory', unit: '%', lines: [['memory', 'RAM', 'memory']] },
  {
    title: 'Network activity',
    network: true,
    unit: 'MB/s',
    lines: [
      ['rx', 'Download'],
      ['tx', 'Upload'],
    ],
  },
  io,
  {
    title: 'Load average',
    lines: [
      ['load', '1 minute'],
      ['load5', '5 minutes'],
      ['load15', '15 minutes'],
    ],
  },
  {
    title: 'CPU time',
    unit: '%',
    lines: [
      ['cpuUser', 'User'],
      ['cpuSystem', 'System'],
      ['cpuIoWait', 'I/O wait'],
      ['cpuSteal', 'Steal'],
      ['cpuIdle', 'Idle'],
    ],
  },
  {
    title: 'RAM allocation',
    unit: 'GB',
    lines: [
      ['ramTotal', 'Total'],
      ['ramUsed', 'Used'],
      ['ramAvailable', 'Available'],
      ['ramFree', 'Free'],
      ['ramCached', 'Cached'],
      ['ramBuffers', 'Buffers'],
    ],
  },
  {
    title: 'Swap space',
    unit: 'GB',
    lines: [
      ['swapTotal', 'Total'],
      ['swapUsed', 'Used'],
      ['swapFree', 'Free'],
    ],
  },
  { title: 'Swap usage', unit: '%', lines: [['swap', 'Swap']] },
  {
    title: 'Swap I/O',
    unit: 'MB/s',
    lines: [
      ['swapIn', 'Read'],
      ['swapOut', 'Write'],
    ],
  },
  {
    title: 'Resource pressure (PSI, avg10)',
    focus: 'pressure',
    unit: '%',
    lines: [
      ['psiCpu', 'CPU'],
      ['psiMemory', 'RAM'],
      ['psiIo', 'I/O'],
    ],
  },
  { title: 'OOM kills', focus: 'oom', lines: [['oom', 'Killed processes', 'danger']] },
]
const drives: Plot[] = [
  { title: 'Disk usage', focus: 'disk', unit: '%', lines: [['percent', 'Used', 'memory']] },
  { title: 'Inode usage', focus: 'inodes', unit: '%', lines: [['inodesPercent', 'Used', 'warning']] },
  {
    title: 'Disk space',
    unit: 'GB',
    lines: [
      ['used', 'Used'],
      ['free', 'Free'],
    ],
  },
  {
    title: 'Inodes',
    lines: [
      ['inodesTotal', 'Total'],
      ['inodesUsed', 'Used'],
      ['inodesFree', 'Free'],
    ],
  },
  io,
  { title: 'IOPS', lines: [['iops', 'IOPS']] },
]
const net: Plot[] = [
  {
    title: 'Interface speed',
    unit: 'MB/s',
    network: true,
    lines: [
      ['rx', 'Download'],
      ['tx', 'Upload'],
    ],
  },
  {
    title: 'Interface traffic',
    unit: 'B',
    lines: [
      ['rxBytes', 'Download'],
      ['txBytes', 'Upload'],
    ],
  },
  {
    title: 'Packet counters',
    lines: [
      ['errors', 'Errors', 'danger'],
      ['dropped', 'Dropped', 'warning'],
    ],
  },
]
const tcp: Plot[] = [
  {
    title: 'TCP connections',
    lines: [
      ['tcpTotal', 'Total'],
      ['tcpEstablished', 'ESTABLISHED'],
      ['tcpListen', 'LISTEN'],
    ],
  },
  {
    title: 'TCP states',
    lines: [
      ['tcpTimeWait', 'TIME_WAIT'],
      ['tcpCloseWait', 'CLOSE_WAIT'],
      ['tcpSynSent', 'SYN_SENT'],
      ['tcpSynReceived', 'SYN_RECV'],
    ],
  },
]

function Grid({
  plots,
  prefix = '',
  metric,
  ...chart
}: ChartData & { plots: Plot[]; prefix?: string; metric?: string }) {
  const t = useT()
  const first = metric && plots.find((p) => p.focus === metric)
  const ordered = first ? [first, ...plots.filter((p) => p !== first)] : plots
  return (
    <div className="two-col detail-charts">
      {ordered.map((p) => (
        <Chart
          key={prefix + p.title}
          {...chart}
          title={t(p.title)}
          metrics={p.lines.map(([key, label, color], i) => ({
            key: prefix + key,
            label: t(label),
            color: color ?? colors[i],
            unit: p.unit,
            network: p.network,
          }))}
        />
      ))}
    </div>
  )
}
export function OverviewCharts({ row, ...chart }: DetailProps) {
  const noIo = row.metric.drives.length > 0 && row.metric.drives.every((d) => d.ioAvailable === false)
  return <Grid plots={overview.filter((p) => !noIo || p !== io)} {...chart} />
}
export function ResourceCharts({
  kind,
  row,
  resource,
  resources,
  choose,
  metric,
  ...chart
}: DeviceProps & { kind: 'net' | 'drive' }) {
  const t = useT()
  const disk = kind === 'drive'
  const names = new Set(
    disk ? row.metric.drives.map((d) => d.mount) : row.metric.interfaces.map((n) => n.name),
  )
  // A mount or interface present at the incident may since have disappeared.
  const prefix = kind + ':'
  if (resources) {
    for (const id of resources) if (id.startsWith(prefix)) names.add(id.slice(prefix.length))
  } else {
    // Older Core and demo series carry all device fields.
    for (const point of chart.data ?? []) {
      for (const key of Object.keys(point.extra ?? {})) {
        if (key.startsWith(prefix)) names.add(key.slice(prefix.length, key.lastIndexOf(':')))
      }
    }
  }
  if (resource) names.add(resource)
  const active = resource ?? [...names][0]
  useEffect(() => {
    // When only historical devices exist, the first response is host-only.
    if (!resource && active) choose(active)
  }, [active, resource, choose])
  const label = t(disk ? 'Mount point' : 'Interface')
  return (
    <>
      {active && (
        <>
          <label className="row chart-resource">
            {label}
            <Select value={active} options={[...names]} onChange={(e) => choose(e.target.value)} />
          </label>
          <Grid
            plots={disk ? drives : net}
            metric={metric}
            prefix={kind + ':' + active + ':'}
            {...chart}
          />
        </>
      )}
      {disk && (
        <Grid plots={[{ title: 'Disk usage', unit: '%', lines: [['disk', 'Total']] }, io]} {...chart} />
      )}
      {!disk && <Grid plots={tcp} {...chart} />}
    </>
  )
}
