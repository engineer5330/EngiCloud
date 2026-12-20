import { create } from 'zustand'
import { persist, createJSONStorage } from 'zustand/middleware'
import { reason } from '@/features/incidents/events'
import { useState, useSyncExternalStore } from 'react'
import { SetupHistory } from '@/features/setup/Report'
import { Link, useNavigate } from '@tanstack/react-router'
import {
  ArrowDown,
  ArrowUp,
  ArrowUpDown,
  ChevronDown,
  Copy,
  Ellipsis,
  Eye,
  EyeOff,
  LayoutGrid,
  List,
  Plus,
  SlidersHorizontal,
  Trash2,
  Pencil,
  Server as ServerIcon,
  ExternalLink,
} from 'lucide-react'
import { useRows, useHistory, useServers } from '@/hooks/data'
import { update, useSetting, usePreferences } from '@/stores/preferences'
import { addServer, openDialog } from '@/stores/dialogs'
import { Button } from '@/components/ui/button'
import {
  Empty,
  IconButton,
  Menu,
  Item,
  SearchBox,
  StatusBadge,
  Tip,
  Field,
  Select,
  Skeleton,
} from '@/components/ui'
import { Flag, CountrySelect } from '@/components/ui/Flag'
import { Spark } from '@/components/charts/Spark'
import { cityName, statusNames, useT, type Key } from '@/locales'
import { clearFilters, filterRows, level, masked } from '@/utils/metrics'
import { duration, scaled } from '@/utils/format'
import { copy } from '@/utils/actions'
import {
  statuses,
  type Server,
  type Row,
  type Sort,
  type SortColumn,
  type Filters,
  type Sample,
} from '@/types'

const columns: [SortColumn, Key][] = [
  ['name', 'Server'],
  ['status', 'Status'],
  ['city', 'Location'],
  ['cpu', 'CPU'],
  ['memory', 'RAM'],
  ['disk', 'Disk'],
  ['rx', 'Download'],
  ['tx', 'Upload'],
  ['uptime', 'Uptime'],
]
function ServerMenu({ server }: { server: Server }) {
  const t = useT(),
    privacy = useSetting('privacy'),
    nav = useNavigate()
  return (
    <Menu
      trigger={
        <Button variant="ghost" size="icon" aria-label={t('Actions') + ' ' + server.name}>
          <Ellipsis />
        </Button>
      }
    >
      <Item onClick={() => nav({ to: '/servers/$id', params: { id: server.id } })}>
        <ExternalLink />
        {t('View details')}
      </Item>
      {!privacy && (
        <Item onClick={() => copy(server.ip)}>
          <Copy />
          {t('Copy IP')}
        </Item>
      )}
      <Item onClick={() => openDialog({ type: 'edit', server })}>
        <Pencil />
        {t('Edit server')}
      </Item>
      <hr />
      <Item danger onClick={() => openDialog({ type: 'delete', server })}>
        <Trash2 />
        {t('Delete server')}
      </Item>
    </Menu>
  )
}
export function Meter({ value }: { value: number }) {
  const v = Math.round(value)
  return (
    <span className={'meter ' + level(v)}>
      <span className="rail">
        <i style={{ width: Math.min(100, v) + '%' }} />
      </span>
      <span className="mono">{v}%</span>
    </span>
  )
}
function Identity({ server: s }: { server: Server }) {
  const privacy = useSetting('privacy'),
    t = useT()
  return (
    <div className="identity">
      <span className="server-icon">
        <ServerIcon />
      </span>
      <div className="min-w-0">
        <Link className="name" to="/servers/$id" params={{ id: s.id }}>
          {s.name}
        </Link>
        {privacy ? (
          <span className="ip">{masked(s.ip, true)}</span>
        ) : (
          <Tip text={t('Copy IP')}>
            <button className="ip" onClick={() => copy(s.ip)}>
              {s.ip}
              <Copy />
            </button>
          </Tip>
        )}
      </div>
    </div>
  )
}
function Reason({ server }: { server: Server }) {
  const t = useT()
  if (!server.reasons?.length || !['warning', 'critical'].includes(server.status)) return null
  const event = server.reasons.find((e) => e.severity === 'critical') ?? server.reasons[0]
  const detail = server.reasons.map((e) => reason(e, t)).join(' · ')
  return (
    <small className={'server-reason ' + server.status} title={detail}>
      {reason(event, t)}
      {server.reasons.length > 1 ? ' +' + (server.reasons.length - 1) : ''}
    </small>
  )
}
function Resources({ row, points, grid }: { row: Row; points?: Sample[]; grid: boolean }) {
  const { metric: m, server: s } = row,
    t = useT(),
    bits = useSetting('units') === 'bits'
  const offline = !!s.offlineAt
  const nav = useNavigate()
  function visit(e: React.MouseEvent) {
    if (
      (e.target as HTMLElement).closest('a,button,[role=menuitem]') ||
      window.getSelection()?.toString()
    )
      return
    void nav({ to: '/servers/$id', params: { id: s.id } })
  }
  const location = (
    <span className="location">
      <Flag code={s.country} />
      <span>{cityName(s.city, t)}</span>
    </span>
  )
  const meter = (key: 'cpu' | 'memory' | 'disk') => (offline ? '—' : <Meter value={m[key]} />)
  const rate = (key: 'rx' | 'tx') =>
    offline ? (
      '—'
    ) : (
      <span className="mono rate">
        {key === 'rx' ? <ArrowDown className="rx" /> : <ArrowUp className="tx" />}
        {scaled(m[key], bits)}
      </span>
    )
  const uptime = offline ? '—' : duration(m.uptime, t)
  if (grid)
    return (
      <article className="panel server-card" onClick={visit}>
        <div className="row">
          <Identity server={s} />
          <div className="ml-auto" />
          <StatusBadge status={s.status} />
          <ServerMenu server={s} />
        </div>
        <Reason server={s} />
        <div className="row muted text-xs">
          {location}
          <span className="ml-auto mono">{uptime}</span>
        </div>
        <div className="card-resources">
          {(['cpu', 'memory', 'disk'] as const).map((k, i) => (
            <div key={k}>
              <span>{t((['CPU', 'RAM', 'Disk'] as const)[i])}</span>
              {meter(k)}
            </div>
          ))}
        </div>
        <div className="card-net">
          <div>
            {rate('rx')}
            {rate('tx')}
          </div>
          {points && !offline && (
            <Spark
              points={points}
              lines={[
                ['rx', 'var(--rx)'],
                ['tx', 'var(--tx)'],
              ]}
            />
          )}
        </div>
      </article>
    )
  return (
    <tr onClick={visit} className={offline ? 'offline-row' : ''}>
      <td>
        <Identity server={s} />
      </td>
      <td>
        <StatusBadge status={s.status} />
        <Reason server={s} />
      </td>
      <td>{location}</td>
      <td>{meter('cpu')}</td>
      <td>{meter('memory')}</td>
      <td>{meter('disk')}</td>
      <td>{rate('rx')}</td>
      <td>{rate('tx')}</td>
      <td className="mono">{uptime}</td>
      <td>
        {points && !offline && (
          <Spark
            points={points}
            lines={[
              ['rx', 'var(--rx)'],
              ['tx', 'var(--tx)'],
            ]}
          />
        )}
        <ServerMenu server={s} />
      </td>
    </tr>
  )
}
function FilterPanel({ filters, patch }: { filters: Filters; patch: (p: Partial<Filters>) => void }) {
  const t = useT(),
    servers = useServers().data ?? []
  const tags = [...new Set(servers.flatMap((s) => s.tags))],
    codes = [...new Set(servers.map((s) => s.country))]
  return (
    <div className="filters panel">
      <Field label={t('Status')}>
        <Select
          options={[['', t('All')], ...statuses.map<[string, string]>((s) => [s, t(statusNames[s])])]}
          value={filters.status}
          onChange={(e) => patch({ status: e.target.value })}
        />
      </Field>
      <Field label={t('Country')}>
        <CountrySelect
          value={filters.country}
          onChange={(country) => patch({ country })}
          codes={codes}
          all={t('All')}
        />
      </Field>
      <Field label={t('Tags')}>
        <Select
          options={[['', t('All')], ...tags]}
          value={filters.tag}
          onChange={(e) => patch({ tag: e.target.value })}
        />
      </Field>
      <Button variant="ghost" onClick={() => patch(clearFilters)}>
        {t('Clear filters')}
      </Button>
    </div>
  )
}
export function AddButton() {
  const t = useT()
  return (
    <Button variant="default" onClick={addServer}>
      <Plus />
      {t('Add server')}
    </Button>
  )
}
function useMedia(condition: string) {
  const [query] = useState(() => matchMedia(condition))
  return useSyncExternalStore(
    (fn) => {
      query.addEventListener('change', fn)
      return () => query.removeEventListener('change', fn)
    },
    () => query.matches,
  )
}

// Address fragments must never persist after IP masking or a page reload.
const addressQuery = (query: string) => /(?:\d{1,3}\.)|:/.test(query)
const useListState = create<{ filters: Filters; sort: Sort | null }>()(
  persist(() => ({ filters: clearFilters, sort: null as Sort | null }), {
    name: 'engicloud:list',
    storage: createJSONStorage(() => sessionStorage),
    partialize: ({ filters, sort }) => ({
      sort,
      filters: addressQuery(filters.query) ? { ...filters, query: '' } : filters,
    }),
  }),
)
usePreferences.subscribe(({ settings }, old) => {
  if (settings.privacy && !old.settings.privacy) {
    const { filters } = useListState.getState()
    if (addressQuery(filters.query)) useListState.setState({ filters: { ...filters, query: '' } })
  }
})
export function ServerList({ page = false }: { page?: boolean }) {
  const t = useT(),
    privacy = useSetting('privacy'),
    view = useSetting('view')
  const { rows, loading } = useRows()
  const { filters, sort } = useListState()
  const set = (filters: Filters) => useListState.setState({ filters })
  const order = (sort: Sort) => useListState.setState({ sort })
  const [shown, show] = useState(false)
  const small = useMedia('(max-width: 1099px)'),
    wide = useMedia('(min-width: 1540px)'),
    grid = small || view === 'grid'
  const showSparks = grid || wide
  const { data: series } = useHistory('live', undefined, showSparks)
  const filtered = filterRows(rows, filters, sort, privacy)
  const count = [filters.country, filters.status, filters.tag].filter(Boolean).length
  const patch = (p: Partial<Filters>) => set({ ...filters, ...p })
  function change(key: SortColumn) {
    order({ key, desc: sort?.key === key ? !sort.desc : !['name', 'city', 'status'].includes(key) })
  }
  const title = (
    <div className="row">
      {page ? <h1>{t('Servers')}</h1> : <h2>{t('Servers')}</h2>}
      <span className="count">{filtered.length}</span>
    </div>
  )
  const articles = filtered.map((row) => (
    <Resources
      key={row.server.id}
      row={row}
      grid={grid}
      points={showSparks ? series?.find((h) => h.id === row.server.id)?.points : undefined}
    />
  ))
  return (
    <section className="server-list">
      {page && (
        <div className="title-row">
          {title}
          <AddButton />
        </div>
      )}
      {page && <SetupHistory />}
      <div className="toolbar">
        {!page && title}
        <div className="tools">
          <SearchBox
            value={filters.query}
            onChange={(query) => patch({ query })}
            placeholder={t('Search servers…')}
          />
          <Button
            onClick={() => show(!shown)}
            aria-expanded={shown}
            className={shown || count ? 'chosen' : ''}
          >
            <SlidersHorizontal />
            {t('Filters')}
            {count ? <span>{count}</span> : null}
          </Button>
          <IconButton
            variant="outline"
            label={privacy ? t('Show IP addresses') : t('Hide IP addresses')}
            onClick={() => update({ privacy: !privacy })}
          >
            {privacy ? <EyeOff /> : <Eye />}
          </IconButton>
          {grid && (
            <Menu
              trigger={
                <Button size="icon" aria-label={t('Sort by')}>
                  <ArrowUpDown />
                </Button>
              }
            >
              {columns.map(([k, label]) => (
                <Item key={k} onClick={() => change(k)}>
                  {t(label)}
                  {sort?.key === k && (sort.desc ? <ArrowDown /> : <ArrowUp />)}
                </Item>
              ))}
            </Menu>
          )}
          {!small && (
            <div className="segments">
              <Tip text={t('Table view')}>
                <button
                  aria-label={t('Table view')}
                  aria-pressed={!grid}
                  onClick={() => update({ view: 'table' })}
                >
                  <List />
                </button>
              </Tip>
              <Tip text={t('Grid view')}>
                <button
                  aria-label={t('Grid view')}
                  aria-pressed={grid}
                  onClick={() => update({ view: 'grid' })}
                >
                  <LayoutGrid />
                </button>
              </Tip>
            </div>
          )}
        </div>
      </div>
      {shown && <FilterPanel filters={filters} patch={patch} />}
      {loading ? (
        <Skeleton height={300} />
      ) : !rows.length ? (
        <Empty title={t('No servers yet')} description={t('Add your first server to start monitoring.')}>
          <AddButton />
        </Empty>
      ) : !filtered.length ? (
        <Empty title={t('No matching servers')}>
          <Button onClick={() => set(clearFilters)}>{t('Clear filters')}</Button>
        </Empty>
      ) : grid ? (
        <div className="server-grid">{articles}</div>
      ) : (
        <div className="panel table-shell">
          <table className="server-table">
            <thead>
              <tr>
                {columns.map(([key, label]) => (
                  <th
                    key={key}
                    aria-sort={sort?.key === key ? (sort.desc ? 'descending' : 'ascending') : 'none'}
                  >
                    <button onClick={() => change(key)}>
                      {t(label)}
                      {sort?.key === key ? (
                        sort.desc ? (
                          <ChevronDown />
                        ) : (
                          <ChevronDown className="rotate-180" />
                        )
                      ) : (
                        <ArrowUpDown />
                      )}
                    </button>
                  </th>
                ))}
                <th>
                  <span className="sr-only">{t('Actions')}</span>
                </th>
              </tr>
            </thead>
            <tbody>{articles}</tbody>
          </table>
        </div>
      )}
    </section>
  )
}
export default function Servers() {
  return <ServerList page />
}
