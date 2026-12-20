import { useState } from 'react'
import { Link } from '@tanstack/react-router'
import { BellRing, Plus, Pencil, Trash2 } from 'lucide-react'
import { toast } from 'sonner'
import { Field, Select, Submit, Skeleton, Modal, Confirm, Empty, IconButton } from '@/components/ui'
import { Button } from '@/components/ui/button'
import { useT, type Key } from '@/locales'
import { useServers } from '@/hooks/data'
import { useMonitors, useUnits } from '@/hooks/monitoring'
import { useSetting } from '@/stores/preferences'
import { severities } from '@/features/incidents/events'
import type { Channel, Rule, Quiet, Schedule } from '@/services/api/notifications'
import { api, useAction, useChannels, useNotifications } from './data'
import { newRule, people, reminders } from './ruleValues'
import { Choices, Filters, LoadError, Toggle, Zone } from './Shared'

const days = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'] as const
type Window = Pick<Quiet, 'start' | 'end' | 'timezone' | 'days'>
function TimeWindow({ value, set }: { value: Window; set: (patch: Partial<Window>) => void }) {
  const t = useT()
  return (
    <>
      <div className="nt-grid">
        <Field label={t('Starts')}>
          <input
            type="time"
            required
            value={value.start}
            onChange={(e) => set({ start: e.target.value })}
          />
        </Field>
        <Field label={t('Ends')}>
          <input type="time" required value={value.end} onChange={(e) => set({ end: e.target.value })} />
        </Field>
        <Zone value={value.timezone} set={(timezone) => set({ timezone })} />
      </div>
      <div className="row wrap" role="group" aria-label={t('Days of week')}>
        {days.map((day, i) => {
          const selected = value.days.includes(i + 1)
          return (
            <Button
              key={day}
              size="sm"
              aria-pressed={selected}
              className={selected ? 'chosen' : ''}
              onClick={() =>
                set({ days: selected ? value.days.filter((d) => d !== i + 1) : [...value.days, i + 1] })
              }
            >
              {t(day)}
            </Button>
          )
        })}
      </div>
      <p className="text-xs muted">
        {t('No days selected means every day. Matching start and end times cover the full day.')}
      </p>
    </>
  )
}

type Targets = Pick<Schedule, 'channels' | 'recipients'>
function Destinations({
  rows,
  value,
  set,
  extra = [],
}: {
  rows: Channel[]
  value: Targets
  set: (patch: Partial<Targets>) => void
  extra?: string[]
}) {
  const t = useT(),
    privacy = useSetting('privacy')
  const options = people(rows, [...value.channels, ...extra], privacy)
  const stale = value.recipients.some((id) => !options.some(([key]) => key === id))
  const missing = value.channels.some((id) => !rows.some((ch) => ch.id === id))
  return (
    <>
      {!rows.length && (
        <Link className="accent" to="/notifications" search={{ section: 'channels' }}>
          {t('Add channel')}
        </Link>
      )}
      <Choices
        label="Channels"
        empty="None"
        value={value.channels}
        set={(channels) => set({ channels })}
        options={rows.map((ch) => [ch.id, ch.name + (ch.enabled ? '' : ' · ' + t('Disabled'))])}
      />
      {options.length + value.recipients.length > 0 && (
        <Choices
          label="Recipients"
          value={value.recipients}
          set={(recipients) => set({ recipients })}
          options={options}
          privateNames={privacy}
        />
      )}
      {(stale || missing) && (
        <p className="warning">{t('Remove unavailable targets or select their channels.')}</p>
      )}
    </>
  )
}

function Sources({ value, set }: { value: Omit<Rule, 'id'>; set: (v: Partial<Rule>) => void }) {
  const t = useT()
  const { data: servers = [] } = useServers()
  const { data: monitors = [], isError } = useMonitors()
  const tags = new Set([...servers.flatMap((s) => s.tags), ...monitors.flatMap((m) => m.config.tags)])
  const [host, setHost] = useState(value.servers[0] ?? '')
  const { data: units } = useUnits(host)
  const [unit, setUnit] = useState('')
  const valid =
    /^[a-zA-Z0-9_][a-zA-Z0-9_:.-]*(?:@[a-zA-Z0-9_][a-zA-Z0-9_:.-]*)?\.service$/.test(unit) &&
    !unit.includes('..') &&
    !value.services.includes(unit)
  const opts = (k: 'country' | 'provider') =>
    [...new Set([value[k], ...servers.map((s) => s[k])].filter(Boolean))].sort()
  return (
    <>
      <div className="form-grid">
        <Field label={t('Country')}>
          <Select
            value={value.country}
            options={[['', t('All')], ...opts('country')]}
            onChange={(e) => set({ country: e.target.value })}
          />
        </Field>
        <Field label={t('Provider')}>
          <Select
            value={value.provider}
            options={[['', t('All')], ...opts('provider')]}
            onChange={(e) => set({ provider: e.target.value })}
          />
        </Field>
      </div>
      <Choices
        compact
        label="Tags"
        value={value.tags}
        set={(tags) => set({ tags })}
        options={[...tags].map((tag) => [tag, tag])}
      />
      <Choices
        compact
        label="Servers"
        value={value.servers}
        set={(servers) => set({ servers })}
        options={servers.map((s) => [s.id, s.name])}
      />
      <Choices
        compact
        label="Monitors"
        value={value.monitors}
        set={(monitors) => set({ monitors })}
        options={monitors.map((m) => [m.id, m.config.name])}
      />
      {isError && <p className="warning">{t('Could not refresh monitors.')}</p>}
      <details className="nt-group">
        <summary>
          {t('Services')} · {value.services.length || t('All')}
        </summary>
        <div className="stack">
          <Field label={t('Load service names from')}>
            <Select
              value={host}
              options={[['', t('Select')], ...servers.map<[string, string]>((s) => [s.id, s.name])]}
              onChange={(e) => setHost(e.target.value)}
            />
          </Field>
          <Choices
            label="Services"
            value={value.services}
            set={(services) => set({ services })}
            options={[
              ...new Set([...value.services, ...(units?.services ?? []).map((s) => s.unit)]),
            ].map((name) => [name, name])}
          />
          <div className="row">
            <input
              maxLength={128}
              aria-label={t('Custom unit')}
              placeholder="nginx.service"
              value={unit}
              onChange={(e) => setUnit(e.target.value)}
            />
            <Button
              disabled={!valid}
              onClick={() => {
                set({ services: [...value.services, unit] })
                setUnit('')
              }}
            >
              {t('Add')}
            </Button>
          </div>
        </div>
      </details>
    </>
  )
}

function RuleEditor({ row, channels, close }: { row?: Rule; channels: Channel[]; close: () => void }) {
  const t = useT(),
    timezone = useSetting('timezone')
  const { busy, run } = useAction()
  const [form, setForm] = useState<Omit<Rule, 'id'>>(() => row ?? newRule(timezone))
  const set = (patch: Partial<Rule>) => setForm({ ...form, ...patch })
  const [intervals, setIntervals] = useState(form.reminders.join(', '))
  const list = reminders(intervals, form.delaySec)
  const firstExtra = list?.find((n) => n === form.escalateAfter) ?? list?.[0] ?? 0
  return (
    <Modal title={t(row ? 'Edit rule' : 'Create rule')} onClose={close} className="nt nt-modal">
      <form
        className="stack"
        onSubmit={async (e) => {
          e.preventDefault()
          if (!list || !form.channels.length) return
          const rule = {
            ...form,
            name: form.name.trim(),
            reminders: list,
            escalateChannels: list.length ? form.escalateChannels : [],
            escalateAfter: form.escalateChannels.length ? firstExtra : 0,
          }
          if (await run(() => api.saveRule(rule, row?.id), 'Changes saved')) close()
        }}
      >
        <Field label={t('Name')}>
          <input
            required
            maxLength={160}
            pattern=".*\S.*"
            value={form.name}
            onChange={(e) => set({ name: e.target.value })}
          />
        </Field>
        <Toggle label="Enabled" value={form.enabled} set={(enabled) => set({ enabled })} />
        <Toggle
          label="Override general rules"
          value={form.override}
          set={(override) => set({ override })}
        />
        <h3 className="nt-divider">{t('When all conditions match')}</h3>
        <p className="text-xs muted">
          {t('Empty filters match everything. Multiple choices in one filter match any of them.')}
        </p>
        <Filters value={form} set={set} />
        <Sources value={form} set={set} />
        <TimeWindow value={form} set={set} />
        <h3 className="nt-divider">{t('Deliver to')}</h3>
        <Destinations
          rows={channels}
          value={form}
          set={set}
          extra={list?.length ? form.escalateChannels : []}
        />
        {!form.channels.length && <p className="muted text-xs">{t('Select at least one channel.')}</p>}
        <Field label={t('Notification delay (seconds)')}>
          <input
            type="number"
            required
            min={0}
            max={86400}
            value={form.delaySec}
            onChange={(e) => set({ delaySec: Number(e.target.value) })}
          />
        </Field>
        <Field label={t('Reminder times after opening (seconds)')}>
          <input
            aria-invalid={!list}
            value={intervals}
            placeholder="900, 1800, 3600"
            onChange={(e) => setIntervals(e.target.value)}
          />
        </Field>
        <p className={list ? 'text-xs muted' : 'text-xs danger'}>
          {t(
            'Enter up to 8 increasing times after the initial delay, up to 604800 seconds. Leave blank to disable reminders.',
          )}
        </p>
        {!!list?.length && (
          <Choices
            label="Additional channels for reminders"
            empty="None"
            options={channels
              .filter((ch) => !form.channels.includes(ch.id))
              .map((ch) => [ch.id, ch.name])}
            value={form.escalateChannels}
            set={(escalateChannels) => set({ escalateChannels })}
          />
        )}
        {!!list?.length && !!form.escalateChannels.length && (
          <Field label={t('First reminder on additional channels')}>
            <Select
              value={String(firstExtra)}
              options={list.map((n) => [String(n), n + ' ' + t('s')])}
              onChange={(e) => set({ escalateAfter: Number(e.target.value) })}
            />
          </Field>
        )}
        <div className="actions wrap">
          <Button onClick={close}>{t('Cancel')}</Button>
          <Submit busy={busy} disabled={!list || !form.channels.length}>
            {t('Save changes')}
          </Submit>
        </div>
      </form>
    </Modal>
  )
}

export function Rules() {
  const t = useT()
  const { data, refetch, isError } = useNotifications(['rules'], api.rules)
  const channels = useChannels(),
    { run } = useAction()
  const [edit, setEdit] = useState<Rule | 'new'>(),
    [remove, setRemove] = useState<Rule>()
  if (!data || !channels.data)
    return isError || channels.isError ? (
      <LoadError
        retry={() => {
          void refetch()
          void channels.refetch()
        }}
      />
    ) : (
      <Skeleton />
    )
  const byId = new Map(channels.data.map((ch) => [ch.id, ch.name]))
  return (
    <>
      <div className="title-row wrap">
        <p className="muted text-sm">
          {t(
            'Without rules, enabled channels receive matching alerts. Disable all rules to pause incident alerts. Overrides take priority.',
          )}
        </p>
        <Button variant="default" onClick={() => setEdit('new')}>
          <Plus />
          {t('Create rule')}
        </Button>
      </div>
      {(isError || channels.isError) && (
        <LoadError
          retry={() => {
            void refetch()
            void channels.refetch()
          }}
        />
      )}
      {!data.length && <Empty title={t('No rules')} />}
      {data.map((row) => (
        <article className="stack panel padded" key={row.id}>
          <div className="title-row wrap">
            <div className="row wrap">
              <BellRing className="accent" />
              <h3>{row.name}</h3>
              <span className={'badge ' + (row.enabled ? 'success' : 'muted')}>
                {t(row.enabled ? 'Enabled' : 'Disabled')}
              </span>
              {row.override && <span className="tag">{t('Override')}</span>}
            </div>
            <div className="row">
              <Button onClick={() => setEdit(row)}>
                <Pencil />
                {t('Edit')}
              </Button>
              <IconButton label={t('Delete rule')} onClick={() => setRemove(row)}>
                <Trash2 />
              </IconButton>
            </div>
          </div>
          <div className="row wrap text-sm">
            {row.tags.map((tag) => (
              <span key={tag} className="tag">
                {tag}
              </span>
            ))}
            {Object.entries(severities).map(
              ([id, label]) =>
                row.severities.includes(id) && (
                  <span key={id} className={'badge ' + id}>
                    {t(label)}
                  </span>
                ),
            )}
            <span className="muted">
              {row.delaySec} {t('s')} →
            </span>
            <strong>{row.channels.map((id) => byId.get(id) ?? t('Unavailable')).join(', ')}</strong>
            {row.reminders.length > 0 && (
              <span className="muted">
                · {t('Reminders')} {row.reminders.join(', ')} {t('s')}
              </span>
            )}
          </div>
        </article>
      ))}
      {edit && (
        <RuleEditor
          row={edit === 'new' ? undefined : edit}
          channels={channels.data}
          close={() => setEdit(undefined)}
        />
      )}
      {remove && (
        <Confirm
          title={t('Delete rule')}
          description={
            remove.name + ' · ' + t('Deleting the last active rule restores default delivery.')
          }
          action={t('Delete')}
          onClose={() => setRemove(undefined)}
          onConfirm={async () => {
            if (await run(() => api.removeRule(remove.id), 'Changes saved')) setRemove(undefined)
          }}
        />
      )}
    </>
  )
}

export function QuietHours() {
  const t = useT()
  const { data, refetch, isError } = useNotifications(['quiet'], api.quiet)
  const [draft, setDraft] = useState<Quiet>()
  const { busy, run } = useAction()
  const value = draft ?? data
  if (!value) return isError ? <LoadError retry={refetch} /> : <Skeleton />
  const set = (patch: Partial<Quiet>) => setDraft({ ...value, ...patch })
  return (
    <form
      className="panel padded stack nt-schedule"
      onSubmit={async (e) => {
        e.preventDefault()
        if (await run(() => api.saveQuiet(value), 'Changes saved')) setDraft(undefined)
      }}
    >
      {isError && <LoadError retry={refetch} />}
      <Toggle label="Quiet hours" value={value.enabled} set={(enabled) => set({ enabled })} />
      <TimeWindow value={value} set={set} />
      <Toggle
        label="Allow critical alerts"
        value={value.criticalBypass}
        set={(criticalBypass) => set({ criticalBypass })}
      />
      <Toggle
        label="Send a summary of missed alerts"
        value={value.summary}
        set={(summary) => set({ summary })}
      />
      <div className="actions">
        <Submit busy={busy}>{t('Save changes')}</Submit>
      </div>
    </form>
  )
}

const metrics: Record<string, Key> = {
  servers: 'Servers',
  monitors: 'Monitors',
  availability: 'Availability',
  incidents: 'Incidents',
  traffic: 'Traffic',
  cpu: 'CPU',
  memory: 'RAM',
  resources: 'Frequent issues',
  certificates: 'Certificates',
  forecast: 'Traffic forecast',
  mttr: 'MTTR',
}

function ReportForm({ row, channels }: { row: Schedule; channels: Channel[] }) {
  const t = useT(),
    { busy, run } = useAction()
  const [draft, setDraft] = useState<Schedule>(),
    [preview, setPreview] = useState<string>()
  const form = draft ?? row
  const set = (patch: Partial<Schedule>) => setDraft({ ...form, ...patch })
  const missing = form.enabled && !form.channels.length
  const weekly = row.period === 'weekly'
  return (
    <form
      className="panel padded stack"
      onSubmit={async (e) => {
        e.preventDefault()
        if (missing) {
          toast.error(t('Select at least one channel.'))
          return
        }
        if (await run(() => api.saveReport(form), 'Changes saved')) setDraft(undefined)
      }}
    >
      <Toggle
        label={weekly ? 'Weekly report' : 'Daily report'}
        value={form.enabled}
        set={(enabled) => set({ enabled })}
      />
      <div className="nt-grid">
        <Field label={t('Send time')}>
          <input
            required
            type="time"
            value={form.time}
            onChange={(e) => set({ time: e.target.value })}
          />
        </Field>
        {weekly && (
          <Field label={t('Day of week')}>
            <Select
              value={form.day}
              options={days.map((d, i) => [String(i + 1), t(d)])}
              onChange={(e) => set({ day: Number(e.target.value) })}
            />
          </Field>
        )}
        <Zone value={form.timezone} set={(timezone) => set({ timezone })} />
      </div>
      <Destinations rows={channels} value={form} set={set} />
      {missing && <p className="warning">{t('Select at least one channel.')}</p>}
      <Choices
        label="Report metrics"
        options={Object.entries(metrics).map(([id, name]) => [id, t(name)])}
        value={form.metrics}
        set={(metrics) => set({ metrics })}
      />
      <div className="actions wrap">
        <Button
          disabled={busy}
          onClick={() =>
            run(
              async () => setPreview((await api.preview({ ...form, enabled: false })).text),
              undefined,
              false,
            )
          }
        >
          {t('Preview')}
        </Button>
        <Submit disabled={missing} busy={busy}>
          {t('Save changes')}
        </Submit>
      </div>
      {preview != null && (
        <Modal title={t('Preview')} onClose={() => setPreview(undefined)}>
          <pre className="block-code whitespace-pre-wrap">{preview}</pre>
        </Modal>
      )}
    </form>
  )
}

export function Reports() {
  const { data, isError, refetch } = useNotifications(['reports'], api.reports)
  const channels = useChannels()
  return (
    <>
      {(isError || channels.isError) && (
        <LoadError
          retry={() => {
            void refetch()
            void channels.refetch()
          }}
        />
      )}
      {data && channels.data ? (
        <div className="nt-reports">
          {data.map((row) => (
            <ReportForm
              row={row}
              key={row.period}
              channels={(channels.data ?? []).filter((c) => c.kind !== 'webhook')}
            />
          ))}
        </div>
      ) : (
        !isError && !channels.isError && <Skeleton />
      )}
    </>
  )
}
