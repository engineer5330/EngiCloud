import { ThresholdFields } from '@/features/settings/Thresholds'
import { clean, useNameCheck } from './info'
import { useState, useEffect, useRef, type FormEvent } from 'react'
import { Check, Copy, LoaderCircle, Trash2 } from 'lucide-react'
import { toast } from 'sonner'
import { useLocation, useNavigate } from '@tanstack/react-router'
import type { ServerInfo, ServerConfig, Server, Quota } from '@/types'
import { Field, Modal, Submit, Select, Switch, Confirm } from '@/components/ui'
import { Button } from '@/components/ui/button'
import { CountrySelect } from '@/components/ui/Flag'
import { useT } from '@/locales'
import { copy, reportError } from '@/utils/actions'
import { services, isLive } from '@/services/api'
import type { Enrollment } from '@/services/api/contracts'
import { installCommand, installerOrigin } from '@/services/api/install'
import { refresh, useServers } from '@/hooks/data'
import { openDialog, closeDialog } from '@/stores/dialogs'

const blank: ServerInfo = {
  name: '',
  city: '',
  provider: '',
  country: isLive ? 'RU' : 'DE',
  description: '',
  tags: [],
  os: 'Ubuntu 24.04 LTS',
  arch: 'x86_64',
}

export function InfoFields({
  value,
  change,
  setup = false,
}: {
  value: ServerInfo
  change: (p: Partial<ServerInfo>) => void
  setup?: boolean
}) {
  const t = useT()
  const optional = (
    <>
      <Field label={t('Provider')}>
        <input
          required={!isLive && !setup}
          maxLength={64}
          pattern={setup ? undefined : '.*\\S.*'}
          value={value.provider}
          onChange={(e) => change({ provider: e.target.value })}
        />
      </Field>
      <Field label={t('Tags')}>
        <input
          maxLength={140}
          placeholder={t('Comma-separated tags')}
          value={value.tags.join(',')}
          onChange={(e) => change({ tags: e.target.value.split(',') })}
        />
      </Field>
      <Field label={t('Description')} wide>
        <textarea
          rows={2}
          maxLength={400}
          placeholder={t('Optional')}
          value={value.description}
          onChange={(e) => change({ description: e.target.value })}
        />
      </Field>
    </>
  )
  return (
    <div className="form-grid">
      <Field label={t('Name')} wide>
        <input
          required
          maxLength={48}
          pattern=".*\S.*"
          value={value.name}
          onChange={(e) => change({ name: e.target.value })}
        />
      </Field>
      <Field label={t('Country')}>
        <CountrySelect value={value.country} onChange={(country) => change({ country })} />
      </Field>
      <Field label={t('City')}>
        <input
          required
          maxLength={48}
          pattern=".*\S.*"
          value={value.city}
          onChange={(e) => change({ city: e.target.value })}
        />
      </Field>
      {setup ? (
        <details className="setup-extra col-span-full">
          <summary>{t('Provider, tags and description')}</summary>
          <div className="form-grid">{optional}</div>
        </details>
      ) : (
        optional
      )}
    </div>
  )
}
export function AddServer({ initial = blank }: { initial?: ServerInfo }) {
  return isLive ? <ConnectServer initial={initial} /> : <DemoAddServer initial={initial} />
}
function SetupChoice({ info }: { info: ServerInfo }) {
  const t = useT()
  return (
    <div className="segments setup-method">
      <button type="button" aria-pressed="true">
        {t('Monitoring only')}
      </button>
      <button
        type="button"
        aria-pressed="false"
        onClick={() => openDialog({ type: 'setup', initial: info })}
      >
        {t('Set up via SSH')}
      </button>
    </div>
  )
}
function ConnectServer({ initial }: { initial: ServerInfo }) {
  const t = useT(),
    valid = useNameCheck()
  const [info, set] = useState(initial)
  const [ticket, issued] = useState<Pick<Enrollment, 'id' | 'expiresAt'> & { command: string }>()
  const [pending, busy] = useState(false)
  const [expired, expire] = useState(false)
  const servers = useServers()
  const connected = !!ticket && servers.data?.some((s) => s.id === ticket.id)
  useEffect(() => {
    if (!ticket || connected) return
    const timer = window.setTimeout(() => expire(true), Math.max(0, ticket.expiresAt - Date.now()))
    return () => clearTimeout(timer)
  }, [ticket, connected])
  async function request(e: FormEvent) {
    e.preventDefault()
    if (pending || !services.servers.invite || !valid(info.name)) return
    busy(true)
    try {
      const origin = installerOrigin()
      const invitation = await services.servers.invite(clean(info))
      const command = installCommand(invitation, origin)
      expire(false)
      issued({ id: invitation.id, expiresAt: invitation.expiresAt, command })
    } catch {
      reportError()
    } finally {
      busy(false)
    }
  }
  return (
    <Modal title={t('Add server')} onClose={closeDialog}>
      {!ticket ? (
        <form onSubmit={request}>
          <SetupChoice info={info} />
          <InfoFields value={info} change={(patch) => set({ ...info, ...patch })} />
          <div className="actions">
            <Button onClick={closeDialog}>{t('Cancel')}</Button>
            <Submit busy={pending}>{t('Continue')}</Submit>
          </div>
        </form>
      ) : connected ? (
        <div className="stack">
          <div className="connection" role="status">
            <Check className="success" />
            <h2>{t('Server connected')}</h2>
            <span>{info.name}</span>
          </div>
          <div className="actions">
            <Button variant="default" onClick={closeDialog}>
              {t('Done')}
            </Button>
          </div>
        </div>
      ) : (
        <form onSubmit={request} className="stack">
          <h3>
            {t('Installation')} · {info.name}
          </h3>
          {expired ? (
            <p className="notice">{t('This command has expired.')}</p>
          ) : (
            <>
              <p className="muted">
                {t('Run once on the target server. Requires Linux, systemd 247+, curl and sudo.')}
              </p>
              <code className="block-code">{ticket.command}</code>
              <p className="notice">{t('The command is valid for 10 minutes. Keep it private.')}</p>
              <div className="row wrap" role="status">
                <LoaderCircle className="animate-spin accent" />
                {t('Waiting for agent')}
              </div>
            </>
          )}
          <div className="actions">
            <Button onClick={closeDialog}>{t('Close')}</Button>
            {expired ? (
              <Submit busy={pending}>{t('Get new command')}</Submit>
            ) : (
              <Button variant="default" onClick={() => copy(ticket.command)}>
                <Copy />
                {t('Copy command')}
              </Button>
            )}
          </div>
        </form>
      )}
    </Modal>
  )
}

function DemoAddServer({ initial }: { initial: ServerInfo }) {
  const t = useT(),
    valid = useNameCheck()
  const [info, set] = useState(initial),
    [step, go] = useState(0),
    [phase, setPhase] = useState(0)
  const started = useRef(false)
  const steps = [t('Server information'), t('Installation'), t('Connection')]
  const command =
    'engicloud-demo install --os ' +
    info.os.split(' ')[0].toLowerCase() +
    ' --arch ' +
    info.arch +
    ' --dry-run'
  useEffect(() => {
    if (step !== 2) return
    const first = setTimeout(() => setPhase(1), 850)
    const second = setTimeout(async () => {
      if (started.current) return
      started.current = true
      try {
        await services.servers.create(clean(info))
        await refresh()
        setPhase(2)
        toast.success(t('Server added'))
      } catch {
        reportError()
        started.current = false
        go(1)
      }
    }, 2150)
    return () => {
      clearTimeout(first)
      clearTimeout(second)
    }
  }, [info, step, t])
  function next(e: FormEvent) {
    e.preventDefault()
    if (step === 2) return closeDialog()
    if (valid(info.name)) go(step + 1)
  }
  return (
    <Modal title={t('Add server')} onClose={closeDialog}>
      {step === 0 && <SetupChoice info={info} />}
      <div className="stepper">
        {steps.map((label, i) => (
          <span key={label} data-active={i <= step}>
            <b>{i < step ? <Check /> : i + 1}</b>
            {label}
          </span>
        ))}
      </div>
      <form onSubmit={next}>
        {step === 0 ? (
          <InfoFields value={info} change={(patch) => set({ ...info, ...patch })} />
        ) : step === 1 ? (
          <div className="stack">
            <div className="form-grid">
              <Field label={t('Operating system')}>
                <Select
                  options={[
                    'Ubuntu 24.04 LTS',
                    'Debian 12',
                    'Fedora 42',
                    'Rocky Linux 9',
                    'AlmaLinux 9',
                  ]}
                  value={info.os}
                  onChange={(e) => set({ ...info, os: e.target.value })}
                />
              </Field>
              <Field label={t('Architecture')}>
                <Select
                  options={['x86_64', 'aarch64']}
                  value={info.arch}
                  onChange={(e) => set({ ...info, arch: e.target.value })}
                />
              </Field>
            </div>
            <p className="notice">
              {t('Demo command only. No installation or real connection will take place.')}
            </p>
            <code className="block-code">{command}</code>
            <div className="row wrap">
              <span className="muted mr-auto">{t('Simulated agent over HTTPS')}</span>
              <Button onClick={() => copy(command)}>
                <Copy />
                {t('Copy command')}
              </Button>
            </div>
          </div>
        ) : (
          <div className="connection">
            {phase === 2 ? (
              <Check className="success" />
            ) : (
              <LoaderCircle className="animate-spin accent" />
            )}
            <h2>{[t('Waiting for agent'), t('Connecting'), t('Server connected')][phase]}</h2>
            <span>{info.name}</span>
          </div>
        )}
        <div className="actions">
          {step !== 2 && (
            <Button onClick={step ? () => go(0) : closeDialog}>{step ? t('Back') : t('Cancel')}</Button>
          )}
          {(step !== 2 || phase === 2) && (
            <Submit>{[t('Continue'), t('Simulate connection'), t('Done')][step]}</Submit>
          )}
        </div>
      </form>
    </Modal>
  )
}
export function QuotaFields({ quota, onChange }: { quota: Quota; onChange: (q: Quota) => void }) {
  const t = useT()
  const [levels, setLevels] = useState((quota.levels ?? [80, 90, 95, 100]).join(', '))
  return (
    <div className="form-grid">
      <Field label={t('Monthly limit (GB)')}>
        <input
          type="number"
          min="1"
          max="100000000"
          required
          value={quota.gb || ''}
          onChange={(e) => onChange({ ...quota, gb: Number(e.target.value) })}
        />
      </Field>
      <Field label={t('Reset day')}>
        <Select
          options={Array.from({ length: 28 }, (_, i) => String(i + 1))}
          value={quota.day}
          onChange={(e) => onChange({ ...quota, day: Number(e.target.value) })}
        />
      </Field>
      <Field label={t('Count traffic')} wide>
        <Select
          value={quota.direction}
          onChange={(e) => onChange({ ...quota, direction: e.target.value as Quota['direction'] })}
          options={[
            ['total', t('Total')],
            ['rx', t('Download')],
            ['tx', t('Upload')],
          ]}
        />
      </Field>
      <Field label={t('Alert levels (%)')} wide>
        <input
          required
          value={levels}
          maxLength={90}
          onChange={(e) => {
            const text = e.currentTarget.value
            const values = text.split(',').map(Number)
            const ok =
              values.length <= 16 &&
              values.every(
                (n, i) => Number.isInteger(n) && n >= 1 && n <= 100 && (!i || n > values[i - 1]),
              )
            e.currentTarget.setCustomValidity(
              ok ? '' : t('Enter increasing percentages from 1 to 100, separated by commas.'),
            )
            setLevels(text)
            if (ok) onChange({ ...quota, levels: values })
          }}
        />
      </Field>
    </div>
  )
}
export function ServerForm({ server, modal = false }: { server: Server; modal?: boolean }) {
  const t = useT(),
    check = useNameCheck()
  const maintenanceLabel = t(
    server.setupMaintenance ? 'Keep maintenance mode on after setup' : 'Maintenance mode',
  )
  const [data, set] = useState<ServerConfig>(server)
  const [saving, busy] = useState(false)
  const patch = (p: Partial<ServerConfig>) => set({ ...data, ...p })
  async function save(e: FormEvent) {
    e.preventDefault()
    if (!check(data.name, server.id)) return
    busy(true)
    try {
      await services.servers.update(server.id, clean(data))
      await refresh()
      toast.success(t('Changes saved'))
      if (modal) closeDialog()
    } catch {
      reportError()
    } finally {
      busy(false)
    }
  }
  const form = (
    <form className="stack" onSubmit={save}>
      <InfoFields value={data} change={patch} />
      <h3>{t('Traffic limit')}</h3>
      <QuotaFields quota={data.quota} onChange={(quota) => patch({ quota })} />
      <div className="setting-row">
        {t('Notifications')}
        <Switch
          label={t('Notifications')}
          checked={data.notifications}
          onChange={(notifications) => patch({ notifications })}
        />
      </div>
      <div className="setting-row">
        {maintenanceLabel}
        <Switch
          label={maintenanceLabel}
          checked={data.maintenance}
          onChange={(maintenance) => patch({ maintenance })}
        />
      </div>
      <details>
        <summary>{t('Override global thresholds')}</summary>
        <ThresholdFields
          local
          rules={data.thresholds}
          onChange={(thresholds) => patch({ thresholds })}
        />
      </details>
      <div className="actions">
        {modal && <Button onClick={closeDialog}>{t('Cancel')}</Button>}
        <Submit busy={saving}>{t('Save changes')}</Submit>
      </div>
    </form>
  )
  return modal ? (
    <Modal title={t('Edit server')} onClose={closeDialog}>
      {form}
    </Modal>
  ) : (
    <div className="stack max-w-2xl">
      <section className="panel padded">{form}</section>
      <div className="panel padded row wrap">
        <p className="muted mr-auto">{t('Delete this server and all associated data.')}</p>
        <Button variant="destructive" onClick={() => openDialog({ type: 'delete', server })}>
          <Trash2 />
          {t('Delete server')}
        </Button>
      </div>
    </div>
  )
}
export function RemoveServer({ server }: { server: Server }) {
  const navigate = useNavigate(),
    location = useLocation(),
    t = useT()
  return (
    <Confirm
      title={t('Delete server') + ' · ' + server.name}
      description={t('This removes its metrics and incident history. This action cannot be undone.')}
      onClose={closeDialog}
      action={t('Delete')}
      onConfirm={async () => {
        try {
          if (location.pathname === '/servers/' + server.id) await navigate({ to: '/servers' })
          await services.servers.remove(server.id)
          await refresh()
          closeDialog()
          toast.success(t('Server deleted'))
        } catch {
          reportError()
        }
      }}
    />
  )
}
