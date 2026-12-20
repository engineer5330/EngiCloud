import { useState, type FormEvent } from 'react'
import { useQuery } from '@tanstack/react-query'
import { Copy, KeyRound } from 'lucide-react'
import { toast } from 'sonner'
import { useT, type Key } from '@/locales'
import { config, isLive, services } from '@/services/api'
import type { Monitor, MonitorConfig, MonitorType } from '@/services/api/monitors'
import { useSetting } from '@/stores/preferences'
import { copy } from '@/utils/actions'
import { Field, Modal, Select, Submit, Switch } from '@/components/ui'
import { Button } from '@/components/ui/button'
import { useServers } from '@/hooks/data'
import { changed } from '@/hooks/monitoring'
import { names, split, isHttp, hasTLS, validate } from './model'

const steps = ['Resource', 'Checks', 'Notifications'] as const

function errorMessage(error: unknown): Key {
  switch (error instanceof Error ? error.message : '') {
    case '400':
      return 'Check the monitor settings and public address.'
    case '403':
      return 'Check your dashboard password.'
    case '409':
      return 'The resource has changed. Refresh and try again.'
    case '429':
      return 'Please wait before trying again.'
    default:
      return 'Something went wrong'
  }
}
export function HeartbeatHelp({ id }: { id: string }) {
  const privacy = useSetting('privacy'),
    t = useT()
  const url = isLive
    ? new URL(config.api + '/heartbeats/' + encodeURIComponent(id), location.href).href
    : 'https://example.invalid/api/v1/heartbeats/' + id
  return (
    <div className="stack">
      <p>{t('Send a POST request with the secret in the Authorization header.')}</p>
      <code className="block-code">
        POST {privacy ? '••••' : url}
        <br />
        Authorization: Bearer &lt;secret&gt;
      </code>
    </div>
  )
}
function Secret({ id, secret, close }: { id: string; secret: string; close: () => void }) {
  const t = useT()
  return (
    <Modal title={t('Heartbeat secret')} onClose={close}>
      <div className="stack">
        <HeartbeatHelp id={id} />
        {isLive && secret ? (
          <>
            <p className="notice">{t('Save this secret now. It will only be shown once.')}</p>
            <code className="block-code">••••••••</code>
            <Button onClick={() => copy(secret)}>
              <Copy />
              {t('Copy secret')}
            </Button>
          </>
        ) : (
          <p className="notice">
            {t('Security controls are simulated. No real credentials are issued.')}
          </p>
        )}
        <div className="actions">
          <Button variant="default" onClick={close}>
            {t('Done')}
          </Button>
        </div>
      </div>
    </Modal>
  )
}
export function Secrets({ monitor: m }: { monitor: Monitor }) {
  const t = useT()
  const username = useSetting('email')
  const [action, set] = useState<'renew' | 'revoke'>()
  const [secret, issue] = useState<string>()
  const [busy, wait] = useState(false)
  const close = () => {
    if (!busy) {
      set(undefined)
      issue(undefined)
    }
  }
  const label = t(action === 'revoke' ? 'Revoke secret' : 'Replace secret')
  async function apply(e: FormEvent<HTMLFormElement>) {
    e.preventDefault()
    const form = e.currentTarget
    const password = String(new FormData(form).get('password') ?? '')
    form.reset()
    wait(true)
    try {
      if (action === 'renew') issue((await services.monitors.renew(m.id, password)).secret)
      else await services.monitors.revoke(m.id, password)
      set(undefined)
      changed('monitors', m.id)
      toast.success(t('Changes saved'))
    } catch (error) {
      toast.error(t(errorMessage(error)))
    } finally {
      wait(false)
    }
  }
  return (
    <section className="stack panel padded">
      <h2>{t('Heartbeat secret')}</h2>
      <HeartbeatHelp id={m.id} />
      <p className="muted">{t(m.hasSecret ? 'Secret configured' : 'No active secret')}</p>
      <div className="row wrap">
        <Button onClick={() => set('renew')}>
          <KeyRound />
          {t('Replace secret')}
        </Button>
        {m.hasSecret && (
          <Button variant="destructive" onClick={() => set('revoke')}>
            {t('Revoke secret')}
          </Button>
        )}
      </div>
      {action && (
        <Modal title={label} onClose={close}>
          <form className="stack" onSubmit={apply}>
            <p>{t('The previous secret will stop working immediately.')}</p>
            {isLive ? (
              <Field label={t('Confirm your EngiCloud password')}>
                <input type="text" hidden autoComplete="username" readOnly value={username} />
                <input
                  type="password"
                  autoComplete="current-password"
                  name="password"
                  required
                  maxLength={256}
                />
              </Field>
            ) : (
              <p className="notice">
                {t('Security controls are simulated. No real credentials are issued.')}
              </p>
            )}
            <div className="actions wrap">
              <Button onClick={close}>{t('Cancel')}</Button>
              <Submit destructive busy={busy}>
                {label}
              </Submit>
            </div>
          </form>
        </Modal>
      )}
      {secret !== undefined && <Secret id={m.id} secret={secret} close={close} />}
    </section>
  )
}
type Result = { id: string; secret?: string }
export function Editor({
  initial,
  id,
  close,
  saved,
}: {
  initial?: MonitorConfig
  id?: string
  close: () => void
  saved: (id: string) => void
}) {
  const t = useT()
  const privacy = useSetting('privacy')
  const [step, go] = useState(0)
  const [type, choose] = useState<MonitorType>(initial?.type ?? 'https')
  const [method, verb] = useState(initial?.method ?? 'GET')
  const [enabled, enable] = useState(initial?.enabled ?? true)
  const [maintenance, maintain] = useState(initial?.maintenance ?? false)
  const [busy, wait] = useState(false)
  const [result, finish] = useState<Result>()
  const [error, warn] = useState<Key>()
  const { data: servers = [] } = useServers()
  const { data: caps } = useQuery({
    queryKey: ['capabilities'],
    queryFn: services.monitors.capabilities,
    throwOnError: false,
  })
  const rules = useQuery({
    queryKey: ['notifications', 'ruleOptions'],
    queryFn: services.notifications.ruleOptions,
    throwOnError: false,
  })
  const http = isHttp(type),
    heartbeat = type === 'heartbeat',
    dns = type === 'dns'
  const base = type === initial?.type ? initial : undefined
  function fields(form: HTMLFormElement): MonitorConfig {
    const data = new FormData(form)
    const read = (name: string) => String(data.get(name) ?? '').trim()
    const numeric = (name: string) => Number(read(name))
    const jsonField = read('jsonField')
    return {
      type,
      name: read('name'),
      address: read('address'),
      description: read('description'),
      port: ['tcp', 'tls'].includes(type) ? numeric('port') : undefined,
      serverId: read('serverId') || undefined,
      tags: split(read('tags')),
      ruleId: read('ruleId') || undefined,
      interval: numeric('interval'),
      timeoutMs: heartbeat ? 5000 : numeric('timeoutMs'),
      failures: numeric('failures'),
      successes: numeric('successes'),
      maintenance,
      enabled,
      ...(http
        ? {
            method,
            codes: split(read('codes')).map(Number),
            redirects: numeric('redirects'),
            ...(method === 'GET'
              ? {
                  text: read('text') || undefined,
                  jsonField: jsonField || undefined,
                  jsonValue: jsonField ? read('jsonValue') || undefined : undefined,
                }
              : {}),
          }
        : {}),
      ...(hasTLS(type) ? { thresholds: split(read('thresholds')).map(Number) } : {}),
      ...(dns
        ? { dnsType: read('dnsType') as MonitorConfig['dnsType'], expected: split(read('expected')) }
        : {}),
      ...(heartbeat ? { grace: numeric('grace') } : { slowMs: numeric('slowMs') }),
    }
  }
  async function submit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault()
    warn(undefined)
    const form = e.currentTarget
    const section = form.querySelectorAll('fieldset')[step]
    for (const input of section.querySelectorAll('input,textarea,select')) {
      if (
        input instanceof HTMLInputElement ||
        input instanceof HTMLTextAreaElement ||
        input instanceof HTMLSelectElement
      )
        if (!input.reportValidity()) return
    }
    const input = fields(form)
    if (step === 0) return go(1)
    const issue = validate(input)
    if (issue) return warn(issue)
    if (step === 1) return go(2)
    if (busy) return
    wait(true)
    try {
      const result: Result = id
        ? await services.monitors.update(id, input)
        : await services.monitors.create(input)
      changed('monitors', result.id)
      if (!id && heartbeat) finish(result)
      else saved(result.id)
      toast.success(t('Changes saved'))
    } catch (error) {
      warn(errorMessage(error))
    } finally {
      wait(false)
    }
  }
  if (result)
    return <Secret id={result.id} secret={result.secret ?? ''} close={() => saved(result.id)} />
  const numeric = (name: string, key: Key, value: number, min: number, max: number) => (
    <Field label={t(key)}>
      <input type="number" name={name} min={min} max={max} defaultValue={value} required />
    </Field>
  )
  const ruleOptions = rules.data ?? []
  return (
    <Modal
      title={t(id ? 'Edit monitor' : 'Create monitor')}
      onClose={() => {
        if (!busy) close()
      }}
      className="availability-editor"
    >
      <div className="stepper">
        {steps.map((label, i) => (
          <span key={label} data-active={i === step}>
            <b>{i + 1}</b>
            {t(label)}
          </span>
        ))}
      </div>
      <form
        noValidate
        autoComplete="off"
        className="stack"
        onSubmit={submit}
        onInput={() => warn(undefined)}
      >
        <fieldset hidden={step !== 0}>
          <div className="form-grid">
            <Field label={t('Name')}>
              <input
                name="name"
                maxLength={100}
                required
                pattern=".*\S.*"
                defaultValue={(initial?.name ?? '') + (initial && !id ? ' · 2' : '')}
              />
            </Field>
            <Field label={t('Type')}>
              <Select
                value={type}
                disabled={!!id}
                onChange={(e) => choose(e.target.value as MonitorType)}
                options={Object.entries(names)
                  .filter(([k]) => k !== 'icmp' || caps?.icmp || type === 'icmp')
                  .map<[string, string]>(([k, label]) => [k, label])}
              />
            </Field>
            {!heartbeat && (
              <Field wide={type !== 'tcp' && type !== 'tls'} label={t('Resource address')}>
                <input
                  key={type}
                  name="address"
                  type={privacy ? 'password' : http ? 'url' : 'text'}
                  autoComplete="off"
                  required
                  maxLength={http ? 2048 : 253}
                  defaultValue={base?.address ?? ''}
                  placeholder={http ? type + '://example.com' : 'example.com'}
                />
              </Field>
            )}
            {(type === 'tcp' || type === 'tls') && numeric('port', 'Port', base?.port ?? 443, 1, 65535)}
            {http && (
              <p className="notice col-span-full">
                {t('Use a matching URL without credentials, query or fragment.')}
              </p>
            )}
            <Field label={t('Server')}>
              <Select
                name="serverId"
                defaultValue={initial?.serverId ?? ''}
                options={[['', t('Optional')], ...servers.map<[string, string]>((s) => [s.id, s.name])]}
              />
            </Field>
            <Field label={t('Tags')}>
              <input
                name="tags"
                defaultValue={initial?.tags.join(', ')}
                placeholder={t('Comma-separated tags')}
              />
            </Field>
            <Field wide label={t('Description')}>
              <textarea name="description" defaultValue={initial?.description} maxLength={1000} />
            </Field>
          </div>
        </fieldset>
        <fieldset hidden={step !== 1}>
          <div className="form-grid">
            <Field label={t('Check interval')}>
              <Select
                name="interval"
                defaultValue={initial?.interval ?? 60}
                options={[30, 60, 120, 300, 600, 900, 1800, 3600].map<[string, string]>((n) => [
                  String(n),
                  n < 60 ? n + ' ' + t('s') : n / 60 + ' ' + t('m'),
                ])}
              />
            </Field>
            {heartbeat
              ? numeric('grace', 'Grace period (s)', base?.grace ?? 60, 0, 86400)
              : numeric('timeoutMs', 'Timeout (ms)', base?.timeoutMs ?? 5000, 500, 20000)}
            {numeric('failures', 'Failures to alert', initial?.failures ?? (heartbeat ? 1 : 3), 1, 10)}
            {numeric(
              'successes',
              'Successes to recover',
              initial?.successes ?? (heartbeat ? 1 : 2),
              1,
              10,
            )}
            {!heartbeat &&
              numeric('slowMs', 'Slow response (ms, 0 disables)', base?.slowMs ?? 1000, 0, 20000)}
            {http && (
              <>
                <Field label={t('Method')}>
                  <Select
                    value={method}
                    onChange={(e) => verb(e.target.value === 'HEAD' ? 'HEAD' : 'GET')}
                    options={['GET', 'HEAD']}
                  />
                </Field>
                <Field label={t('Allowed HTTP codes')}>
                  <input name="codes" defaultValue={base?.codes?.join(', ') ?? '200'} required />
                </Field>
                {numeric('redirects', 'Max redirects', base?.redirects ?? 3, 0, 5)}
                {method === 'GET' && (
                  <>
                    <Field wide label={t('Required response text')}>
                      <input name="text" maxLength={256} defaultValue={base?.text} />
                    </Field>
                    <Field label={t('JSON field')}>
                      <input
                        name="jsonField"
                        maxLength={128}
                        defaultValue={base?.jsonField}
                        placeholder="data.status"
                      />
                    </Field>
                    <Field label={t('Expected value')}>
                      <input name="jsonValue" maxLength={256} defaultValue={base?.jsonValue} />
                    </Field>
                  </>
                )}
              </>
            )}
            {dns && (
              <>
                <Field label={t('Record type')}>
                  <Select
                    name="dnsType"
                    defaultValue={base?.dnsType}
                    options={['A', 'AAAA', 'CNAME', 'MX', 'TXT', 'NS']}
                  />
                </Field>
                <Field wide label={t('Expected records, separated by commas')}>
                  <input name="expected" defaultValue={base?.expected?.join(', ')} />
                </Field>
              </>
            )}
            {hasTLS(type) && (
              <Field wide label={t('Certificate warnings (days)')}>
                <input
                  name="thresholds"
                  defaultValue={base?.thresholds?.join(', ') ?? '30, 14, 7, 3, 1'}
                />
              </Field>
            )}
          </div>
        </fieldset>
        <fieldset hidden={step !== 2}>
          <div className="stack">
            <Field label={t('Notification rule')}>
              <Select
                name="ruleId"
                key={rules.isPending ? 'pending' : 'loaded'}
                defaultValue={initial?.ruleId ?? ''}
                options={[
                  ['', t('Use global settings')],
                  ...ruleOptions.map<[string, string]>((s) => [s.id, s.name]),
                  ...(initial?.ruleId && !ruleOptions.some((rule) => rule.id === initial.ruleId)
                    ? [[initial.ruleId, t('Unavailable rule')] as [string, string]]
                    : []),
                ]}
              />
            </Field>
            {rules.isError && <p className="notice">{t('Could not load notification rules.')}</p>}
            <div className="setting-row">
              {t('Enabled')}
              <Switch checked={enabled} onChange={enable} label={t('Enabled')} />
            </div>
            <div className="setting-row">
              {t('Maintenance mode')}
              <Switch checked={maintenance} onChange={maintain} label={t('Maintenance mode')} />
            </div>
            {!isLive && <p className="notice">{t('Demo checks run locally without network access.')}</p>}
          </div>
        </fieldset>
        {error && (
          <p className="danger" role="alert">
            {t(error)}
          </p>
        )}
        <div className="actions wrap">
          {step > 0 && (
            <Button
              disabled={busy}
              onClick={() => {
                go(step - 1)
                warn(undefined)
              }}
            >
              {t('Back')}
            </Button>
          )}
          <Submit busy={busy}>
            {t(step < 2 ? 'Continue' : id ? 'Save changes' : 'Create monitor')}
          </Submit>
        </div>
      </form>
    </Modal>
  )
}
