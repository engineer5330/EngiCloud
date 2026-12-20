import { useState, type FormEvent } from 'react'
import { CalendarClock, Pencil, Plus, Trash2 } from 'lucide-react'
import { toast } from 'sonner'
import { useT, type Key } from '@/locales'
import { services } from '@/services/api'
import type { Schedule, Maintenance as Window } from '@/services/api/maintenance'
import { client, useServers } from '@/hooks/data'
import { useMonitors, useUnits, useWindows } from '@/hooks/monitoring'
import { useSetting } from '@/stores/preferences'
import { dateTime } from '@/utils/format'
import { reportError } from '@/utils/actions'
import { zones, wallTime, instant } from '@/utils/schedule'
import {
  Confirm,
  Empty,
  Field,
  IconButton,
  Modal,
  Select,
  Skeleton,
  Submit,
  Switch,
} from '@/components/ui'
import { Button } from '@/components/ui/button'
import { Pager } from '@/components/ui/Pager'

const repeats: Record<Schedule['repeat'], Key> = {
  once: 'Once',
  daily: 'Daily',
  weekly: 'Weekly',
  monthly: 'Monthly',
}
const groups = { servers: 'Servers', monitors: 'Monitors', tags: 'Tags', services: 'Services' } as const
type Target = keyof typeof groups
type Labels = Record<Target, Map<string, string>>
function useLabels(): Labels {
  const { data: servers = [] } = useServers(),
    { data: monitors = [] } = useMonitors()
  const tags = [...servers.flatMap((s) => s.tags), ...monitors.flatMap((m) => m.config.tags)]
  return {
    servers: new Map(servers.map((s) => [s.id, s.name])),
    monitors: new Map(monitors.map((m) => [m.id, m.config.name])),
    tags: new Map(tags.map((k) => [k, k])),
    services: new Map(),
  }
}
function targetName(key: Target, id: string, labels: Labels) {
  if (key === 'services') {
    const [server, unit] = id.split('/')
    return (labels.servers.get(server) ?? server) + ' · ' + unit
  }
  return labels[key].get(id) ?? id
}
async function refresh() {
  await Promise.all(
    ['maintenance', 'servers', 'monitors', 'units', 'events'].map((key) =>
      client.invalidateQueries({ queryKey: [key] }),
    ),
  )
}

function Editor({ value, close }: { value?: Window; close: () => void }) {
  const t = useT(),
    labels = useLabels()
  const tz = useSetting('timezone')
  const [now] = useState(() => Math.floor(Date.now() / 60000) * 60000)
  const [input, set] = useState<Schedule>(
    () =>
      value ?? {
        name: '',
        description: '',
        timezone: tz,
        repeat: 'once',
        start: now,
        end: now + 3600000,
        servers: [],
        monitors: [],
        services: [],
        tags: [],
        suppress: true,
        exclude: true,
      },
  )
  const [start, from] = useState(() => wallTime(input.start, input.timezone)),
    [end, until] = useState(() => wallTime(input.end, input.timezone))
  const [busy, wait] = useState(false),
    [issue, warn] = useState<Key>()
  const [host, choose] = useState('')
  const { data: units } = useUnits(host)
  for (const unit of units?.services ?? []) labels.services.set(host + '/' + unit.unit, unit.unit)
  function patch(values: Partial<Schedule>) {
    set({ ...input, ...values })
  }
  function select(key: Target, id: string) {
    if (!id) return
    patch({ [key]: input[key].includes(id) ? input[key].filter((v) => v !== id) : [...input[key], id] })
  }
  async function submit(e: FormEvent) {
    e.preventDefault()
    const first = instant(start, input.timezone),
      last = instant(end, input.timezone)
    if (first == null || last == null || last <= first)
      return warn('Check both local times and the selected time zone.')
    if (last - first > 86400000 * { once: 365, daily: 1, weekly: 7, monthly: 28 }[input.repeat])
      return warn('The window is too long for this schedule.')
    const count =
      input.servers.length + input.monitors.length + input.services.length + input.tags.length
    if (!count || count > 256) return warn('Select between 1 and 256 targets.')
    const {
      name,
      description,
      timezone,
      repeat,
      servers,
      monitors,
      tags,
      services: units,
      suppress,
      exclude,
    } = input
    wait(true)
    try {
      await services.maintenance.save(
        {
          name: name.trim(),
          description,
          timezone,
          repeat,
          servers,
          monitors,
          tags,
          services: units,
          suppress,
          exclude,
          start: first,
          end: last,
        },
        value?.id,
      )
      await refresh()
      toast.success(t('Changes saved'))
      close()
    } catch {
      warn('Check the schedule and selected resources.')
    } finally {
      wait(false)
    }
  }
  return (
    <Modal
      title={t(value ? 'Edit window' : 'Schedule maintenance')}
      className="availability-editor"
      onClose={() => {
        if (!busy) close()
      }}
    >
      <form className="stack" onSubmit={submit} onInput={() => warn(undefined)}>
        <div className="form-grid">
          <Field wide label={t('Name')}>
            <input
              required
              pattern=".*\S.*"
              maxLength={160}
              value={input.name}
              onChange={(e) => patch({ name: e.target.value })}
            />
          </Field>
          <Field wide label={t('Description')}>
            <textarea
              value={input.description}
              maxLength={2000}
              onChange={(e) => patch({ description: e.target.value })}
            />
          </Field>
          <Field label={t('Time zone')}>
            <Select
              options={zones}
              value={input.timezone}
              onChange={(e) => patch({ timezone: e.target.value })}
            />
          </Field>
          <Field label={t('Repeat')}>
            <Select
              options={Object.entries(repeats).map(([id, k]) => [id, t(k)])}
              value={input.repeat}
              onChange={(e) => patch({ repeat: e.target.value as Schedule['repeat'] })}
            />
          </Field>
          <Field label={t('Starts')}>
            <input
              type="datetime-local"
              required
              step={1}
              value={start}
              onChange={(e) => from(e.target.value)}
            />
          </Field>
          <Field label={t('Ends')}>
            <input
              type="datetime-local"
              required
              step={1}
              value={end}
              onChange={(e) => until(e.target.value)}
            />
          </Field>
        </div>
        <h3>{t('Maintenance targets')}</h3>
        <div className="form-grid">
          {(['servers', 'monitors', 'tags'] as const).map((key) => (
            <Field label={t(groups[key])} key={key}>
              <Select
                value=""
                onChange={(e) => select(key, e.target.value)}
                options={[
                  ['', t('Select')],
                  ...Array.from(labels[key]).filter(([id]) => !input[key].includes(id)),
                ]}
              />
            </Field>
          ))}
          <Field label={t('Service host')}>
            <Select
              value={host}
              onChange={(e) => choose(e.target.value)}
              options={[['', t('Select')], ...Array.from(labels.servers)]}
            />
          </Field>
          {host && (
            <Field wide label={t('Services')}>
              <Select
                value=""
                onChange={(e) => select('services', e.target.value)}
                options={[
                  ['', t(units && !units.services.length ? 'No services selected' : 'Select')],
                  ...Array.from(labels.services).filter(([id]) => !input.services.includes(id)),
                ]}
              />
            </Field>
          )}
        </div>
        <div className="row wrap">
          {(Object.keys(groups) as Target[]).flatMap((key) =>
            input[key].map((id) => (
              <button
                type="button"
                className="tag"
                key={key + id}
                onClick={() => select(key, id)}
                aria-label={t('Remove') + ' ' + targetName(key, id, labels)}
              >
                {t(groups[key])} · {targetName(key, id, labels)} ×
              </button>
            )),
          )}
        </div>
        <div className="setting-row">
          {t('Suppress notifications')}
          <Switch
            label={t('Suppress notifications')}
            checked={input.suppress}
            onChange={(suppress) => patch({ suppress })}
          />
        </div>
        <div className="setting-row">
          {t('Exclude from availability')}
          <Switch
            label={t('Exclude from availability')}
            checked={input.exclude}
            onChange={(exclude) => patch({ exclude })}
          />
        </div>
        {issue && (
          <p className="danger" role="alert">
            {t(issue)}
          </p>
        )}
        <div className="actions wrap">
          <Button onClick={close}>{t('Cancel')}</Button>
          <Submit busy={busy}>{t(value ? 'Save changes' : 'Create')}</Submit>
        </div>
      </form>
    </Modal>
  )
}

export default function Maintenance() {
  const t = useT(),
    labels = useLabels(),
    dateFormat = useSetting('dateFormat')
  const { data } = useWindows()
  const [edit, set] = useState<Window | 'create'>(),
    [remove, ask] = useState<Window>()
  const [page, change] = useState(1)
  const total = data?.length ?? 0
  const current = Math.min(page, Math.max(1, Math.ceil(total / 25)))
  const windows = data?.slice((current - 1) * 25, current * 25)
  async function erase() {
    if (!remove) return
    try {
      await services.maintenance.remove(remove.id)
      await refresh()
      ask(undefined)
    } catch {
      reportError()
    }
  }
  return (
    <div className="stack">
      <div className="title-row wrap">
        <h1>{t('Maintenance')}</h1>
        <Button variant="default" onClick={() => set('create')}>
          <Plus />
          {t('Schedule maintenance')}
        </Button>
      </div>
      <p className="muted">{t('Checks and metrics continue during maintenance.')}</p>
      {!windows ? (
        <Skeleton />
      ) : !windows.length ? (
        <Empty title={t('No maintenance windows')} />
      ) : (
        windows.map((w) => {
          const stamp = (at: number) => dateTime(at, { dateFormat, timezone: w.timezone })
          return (
            <article className="panel padded stack" key={w.id}>
              <div className="title-row wrap">
                <div className="row wrap">
                  <CalendarClock />
                  <h2 className="break-words">{w.name}</h2>
                  {w.active && <span className="badge maintenance">{t('Active')}</span>}
                </div>
                <div className="row">
                  <IconButton label={t('Edit window') + ' ' + w.name} onClick={() => set(w)}>
                    <Pencil />
                  </IconButton>
                  <IconButton label={t('Delete') + ' ' + w.name} onClick={() => ask(w)}>
                    <Trash2 />
                  </IconButton>
                </div>
              </div>
              <div className="row wrap text-sm">
                <span className="mono">
                  {stamp(w.start)} – {stamp(w.end)}
                </span>
                <span className="muted">
                  {w.timezone} · {t(repeats[w.repeat])}
                </span>
              </div>
              {w.description && <p className="muted break-words">{w.description}</p>}
              <div className="row wrap">
                {(Object.keys(groups) as Target[]).flatMap((key) =>
                  w[key].map((id) => (
                    <span key={key + id} className="tag">
                      {t(groups[key])} · {targetName(key, id, labels)}
                    </span>
                  )),
                )}
              </div>
              <div className="row wrap text-xs muted">
                {t('Suppress notifications')} · {t(w.suppress ? 'Yes' : 'No')}{' '}
                <span>
                  {t('Exclude from availability')} · {t(w.exclude ? 'Yes' : 'No')}
                </span>
              </div>
            </article>
          )
        })
      )}
      <Pager page={current} total={total} change={change} />
      {edit && <Editor value={edit === 'create' ? undefined : edit} close={() => set(undefined)} />}
      {remove && (
        <Confirm
          title={t('Delete window')}
          description={remove.name}
          action={t('Delete')}
          onClose={() => ask(undefined)}
          onConfirm={erase}
        />
      )}
    </div>
  )
}
