import { useState, type FormEvent } from 'react'
import { useQuery } from '@tanstack/react-query'
import { toast } from 'sonner'
import { Plus, SlidersHorizontal, X } from 'lucide-react'
import { useT } from '@/locales'
import { usePreferences } from '@/stores/preferences'
import { useUnits } from '@/hooks/monitoring'
import { client } from '@/hooks/data'
import { dateTime, percent, bytes, duration } from '@/utils/format'
import { reportError } from '@/utils/actions'
import { services } from '@/services/api'
import type { ActiveState, Service, ServiceConfig } from '@/services/api/services'
import { Button } from '@/components/ui/button'
import { Empty, Field, IconButton, Modal, Skeleton, Submit, Switch } from '@/components/ui'
import { DataTable, Pairs } from '@/components/ui/DataTable'
import { Pager } from '@/components/ui/Pager'
import { states, issues, templates, validUnit } from './model'

function Configure({ id, initial, close }: { id: string; initial: Service[]; close: () => void }) {
  const t = useT()
  const [list, update] = useState<ServiceConfig[]>(() =>
    initial.map(({ unit, expectEnabled }) => ({ unit, expectEnabled })),
  )
  const [name, set] = useState('')
  const [busy, wait] = useState(false)
  const valid = validUnit(name) && !list.some((row) => row.unit === name) && list.length < 32
  function add(unit: string) {
    if (list.length < 32 && validUnit(unit) && !list.some((s) => s.unit === unit)) {
      update([...list, { unit, expectEnabled: false }])
      set('')
    }
  }
  async function submit(e: FormEvent) {
    e.preventDefault()
    if (name) {
      if (valid) add(name)
      return
    }
    wait(true)
    try {
      await services.units.update(id, list)
      await Promise.all(
        ['units', 'events', 'servers'].map((key) => client.invalidateQueries({ queryKey: [key] })),
      )
      toast.success(t('Changes saved'))
      close()
    } catch {
      reportError()
    } finally {
      wait(false)
    }
  }
  return (
    <Modal
      title={t('Select services')}
      onClose={() => {
        if (!busy) close()
      }}
    >
      <form className="stack" onSubmit={submit}>
        <p className="notice">
          {t('Read-only monitoring. A selection never changes systemd settings.')}
        </p>
        <div className="row wrap">
          {templates
            .filter((unit) => !list.some((s) => s.unit === unit))
            .map((unit) => (
              <Button key={unit} size="sm" disabled={list.length >= 32} onClick={() => add(unit)}>
                <Plus />
                {unit.slice(0, -8)}
              </Button>
            ))}
        </div>
        <div className="row items-end">
          <Field wide label={t('Custom unit')}>
            <input
              value={name}
              maxLength={128}
              placeholder="worker@1.service"
              onChange={(e) => set(e.target.value)}
            />
          </Field>
          <Button disabled={!valid} onClick={() => add(name)}>
            {t('Add')}
          </Button>
        </div>
        {name && !valid && (
          <p role="alert" className="danger text-sm">
            {t('Enter a unique .service name. Up to 32 units.')}
          </p>
        )}
        <h3>
          {t('Services')} · {list.length} / 32
        </h3>
        {list.map(({ unit, expectEnabled }) => (
          <div className="setting-row wrap" key={unit}>
            <span className="mono break-words">{unit}</span>
            <div className="row">
              <span>{t('Expect autostart')}</span>
              <Switch
                checked={expectEnabled}
                label={t('Expect autostart') + ' ' + unit}
                onChange={(value) =>
                  update(list.map((s) => (s.unit === unit ? { ...s, expectEnabled: value } : s)))
                }
              />
              <IconButton
                label={t('Remove') + ' ' + unit}
                onClick={() => update(list.filter((s) => s.unit !== unit))}
              >
                <X />
              </IconButton>
            </div>
          </div>
        ))}
        <div className="actions">
          <Button onClick={close}>{t('Cancel')}</Button>
          <Submit busy={busy} disabled={!!name}>
            {t('Save changes')}
          </Submit>
        </div>
      </form>
    </Modal>
  )
}
function State({ state }: { state: ActiveState }) {
  const t = useT()
  const color =
    state === 'active'
      ? 'success'
      : state === 'failed' || state === 'inactive' || state === 'notInstalled'
        ? 'critical'
        : state === 'unknown' || state === 'unsupported'
          ? 'muted'
          : 'warning'
  return (
    <span className={'badge ' + color}>
      <i className="dot" />
      {t(states[state])}
    </span>
  )
}
function History({ id, unit }: { id: string; unit: string }) {
  const t = useT(),
    prefs = usePreferences((s) => s.settings)
  const [page, change] = useState(1)
  const { data } = useQuery({
    queryKey: ['units', id, unit, page],
    queryFn: () => services.units.history(id, unit, page),
  })
  if (!data) return <Skeleton />
  const stamp = (time: number) => dateTime(time, prefs, 'date') + ' ' + dateTime(time, prefs, 'time')
  return (
    <div className="stack unit-history">
      <DataTable
        headers={['Period', 'Uptime', 'Downtime', 'Failures', 'Restarts', 'Availability']}
        rows={data.windows.map((w) => [
          t(w.days === 1 ? '24H' : w.days === 7 ? '7D' : '30D'),
          w.availability == null ? '—' : duration(w.uptimeMs, t),
          w.availability == null ? '—' : duration(w.downMs, t),
          w.failures,
          w.restarts,
          w.availability == null ? '—' : w.availability.toFixed(3) + '%',
        ])}
      />
      <h3>{t('Service history')}</h3>
      {data.items.length ? (
        <DataTable
          headers={['Started at', 'Ended at', 'Status', 'Restarts', 'Excluded']}
          rows={data.items.map((r) => [
            stamp(r.start),
            r.end ? stamp(r.end) : '—',
            <State state={r.activeState} />,
            r.restarts,
            t(r.excluded ? 'Yes' : 'No'),
          ])}
        />
      ) : (
        <p className="muted">{t('No data')}</p>
      )}
      <Pager page={page} total={data.total} change={change} />
    </div>
  )
}
function Card({ service: s, id, expanded }: { service: Service; id: string; expanded: boolean }) {
  const t = useT(),
    prefs = usePreferences((s) => s.settings)
  const [open, show] = useState(expanded)
  return (
    <article className="panel stack padded section">
      <div className="title-row wrap">
        <div className="row wrap">
          <h3 className="mono break-words">{s.unit}</h3>
          <State state={s.activeState} />
        </div>
        <Button size="sm" aria-expanded={open} onClick={() => show(!open)}>
          {t('Service history')}
        </Button>
      </div>
      {s.description && !prefs.privacy && <p className="muted break-words">{s.description}</p>}
      {s.reason && <p className="notice">{t(issues[s.reason])}</p>}
      <Pairs
        pairs={[
          ['ActiveState', s.activeState],
          ['SubState', s.subState ?? '—'],
          [
            'Autostart',
            s.enabled == null ? (
              '—'
            ) : (
              <span className={!s.enabled && s.expectEnabled ? 'warning' : ''}>
                {t(s.enabled ? 'Enabled' : 'Disabled')}
              </span>
            ),
          ],
          ['Started at', s.startedAt ? dateTime(s.startedAt, prefs) : '—'],
          ['Uptime', s.uptimeMs == null ? '—' : duration(s.uptimeMs, t)],
          ['Restarts · 24H', s.restarts],
          ['Exit code', s.exitCode ?? '—'],
          ['RAM', s.ramBytes == null ? '—' : bytes(s.ramBytes / 1e6)],
          ['CPU', s.cpuPercent == null ? '—' : percent(s.cpuPercent)],
          ['Last sample', s.updatedAt ? dateTime(s.updatedAt, prefs) : '—'],
        ]}
      />
      {open && <History id={id} unit={s.unit} />}
    </article>
  )
}
export default function Services({ id, focus }: { id: string; focus?: string }) {
  const t = useT()
  const [edit, show] = useState(false)
  const { data } = useUnits(id)
  if (!data) return <Skeleton />
  const rows = focus
    ? [...data.services].sort((a, b) => Number(b.unit === focus) - Number(a.unit === focus))
    : data.services
  return (
    <>
      <div className="title-row wrap">
        <h2>{t('Services')} · systemd</h2>
        <Button onClick={() => show(true)}>
          <SlidersHorizontal />
          {t('Select services')}
        </Button>
      </div>
      {!data.capable && <p className="notice">{t(issues.legacy)}</p>}
      {!rows.length ? (
        <Empty title={t('No services selected')} />
      ) : (
        rows.map((service) => (
          <Card key={service.unit} service={service} id={id} expanded={focus === service.unit} />
        ))
      )}
      {edit && <Configure id={id} initial={rows} close={() => show(false)} />}
    </>
  )
}
