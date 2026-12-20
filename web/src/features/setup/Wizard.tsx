import { useEffect, useLayoutEffect, useRef, useState, type FormEvent } from 'react'
import { Check, Fingerprint, Info, ShieldAlert, ShieldCheck } from 'lucide-react'
import { Field, Modal, Select, Submit } from '@/components/ui'
import { Button } from '@/components/ui/button'
import { useT, type Key } from '@/locales'
import { isLive, services } from '@/services/api'
import type { FirewallChoice, HostCheck, SetupPlan, SshTarget, SetupProfile } from '@/services/api/setup'
import type { Server, ServerInfo } from '@/types'
import { useSetting } from '@/stores/preferences'
import { closeDialog, openDialog } from '@/stores/dialogs'
import { client, useSetup } from '@/hooks/data'
import { masked } from '@/utils/metrics'
import { InfoFields } from '../servers/forms'
import { clean, useNameCheck } from '../servers/info'
import { Profile } from './Profile'
import { Review, TargetSummary } from './Report'
import { type SetupDefaults, cleanProfile, standard, validRules, problem } from './model'

interface Props {
  initial?: ServerInfo
  server?: Server
  retry?: SetupDefaults
  firewallOnly?: boolean
}
const labels = ['Connection', 'Configuration', 'Access', 'Review'] as const
const actions = ['Continue', 'Get SSH fingerprint', 'Check server', 'Apply plan'] as const

export function Wizard({ initial, server, retry, firewallOnly = false }: Props) {
  const t = useT(),
    validName = useNameCheck(),
    privacy = useSetting('privacy')
  const setup = useSetup(server?.id)
  const serverId = server?.id ?? retry?.serverId ?? undefined
  const [step, go] = useState(0)
  const [info, edit] = useState<ServerInfo>(
    () =>
      initial ??
      server ?? {
        name: '',
        country: isLive ? 'RU' : 'DE',
        city: '',
        provider: '',
        tags: [],
        description: '',
        os: '',
        arch: '',
        ...retry?.info,
      },
  )
  const [target, editTarget] = useState<SshTarget>(
    () =>
      retry?.target ?? {
        ip: server?.ip ?? '',
        port: 22,
        user: isLive ? 'root' : 'ubuntu',
      },
  )
  const [method, setMethod] = useState<'key' | 'password'>(target.user === 'root' ? 'password' : 'key')
  const examples = setup.data?.examples ?? []
  const ip = target.ip || examples[0]?.ip || ''
  const [profile, change] = useState<SetupProfile>(() =>
    firewallOnly
      ? { ...standard, updates: false, docker: false, rules: retry?.rules ?? [] }
      : (retry?.profile ?? standard),
  )
  const [check, setCheck] = useState<HostCheck>()
  const [plan, setPlan] = useState<SetupPlan>()
  const [error, fail] = useState<Key>()
  const [busy, wait] = useState(false)
  const [expired, expire] = useState(false)
  const unmounted = useRef(false),
    waiting = useRef('')
  const body = useRef<HTMLDivElement>(null)
  const [verified, verify] = useState(false)
  const owner = useSetting('email')
  const harden = method === 'key' && target.user !== 'root'
  const changed = check?.previous && check.previous !== check.fingerprint
  const unavailable = isLive && (!setup.data?.available || !window.isSecureContext)
  const expires = step === 2 ? check?.expiresAt : step === 3 ? plan?.expiresAt : undefined
  const stop = () => {
    const id = waiting.current
    waiting.current = ''
    if (id) void services.setup.cancel(id).catch(() => undefined)
  }
  useEffect(() => {
    unmounted.current = false
    return () => {
      unmounted.current = true
      stop()
    }
  }, [])
  useEffect(() => {
    expire(false)
    if (!expires) return
    const timer = window.setTimeout(
      () => {
        body.current
          ?.querySelectorAll<HTMLInputElement>('input[type=file],input[type=password]')
          .forEach((input) => {
            input.value = ''
          })
        verify(false)
        expire(true)
        stop()
      },
      Math.max(0, expires - Date.now()),
    )
    return () => clearTimeout(timer)
  }, [expires])
  useLayoutEffect(() => {
    const container = body.current
    if (!container) return
    container.scrollTop = 0
    container.focus({ preventScroll: true })
  }, [step])
  useEffect(() => {
    if (error) body.current?.querySelector('[role=alert]')?.scrollIntoView({ block: 'nearest' })
  }, [error])
  function back() {
    stop()
    setPlan(undefined)
    setCheck(undefined)
    fail(undefined)
    if (step === 0) {
      if (initial && !serverId) openDialog({ type: 'add', initial: info })
      else closeDialog()
    } else go(step >= 2 ? 1 : 0)
  }
  function selectChoice(choice: FirewallChoice) {
    if (!plan) return
    setPlan({
      ...plan,
      firewallMode: choice.mode,
      profile: { ...plan.profile, firewall: choice.mode !== 'preserve', rules: choice.rules },
      issues: choice.issues,
      steps: choice.steps,
    })
    fail(undefined)
  }
  function remember(id: string) {
    waiting.current = id
    if (unmounted.current) stop()
  }
  function patch(p: Partial<SshTarget>) {
    editTarget({ ...target, ...p })
  }
  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (busy || unavailable) return
    if (expired) {
      back()
      return
    }
    const form = event.currentTarget
    const data = new FormData(form)
    fail(undefined)
    if (step === 0) {
      if (!serverId && !validName(info.name)) return
      edit(clean(info))
      if (!ip.trim()) return fail(problem('invalid'))
      editTarget({ ...target, ip: ip.trim() })
      if (!harden) change({ ...profile, disablePassword: false, disableRoot: false })
      go(1)
      return
    }
    wait(true)
    try {
      if (step === 1) {
        if (!validRules(cleanProfile(profile).rules))
          return fail(
            'Review ports and sources. Networks for the same port and protocol must not overlap.',
          )
        form.querySelectorAll<HTMLInputElement>('input[type=password][name]').forEach((input) => {
          input.value = ''
        })
        const ticket = await services.setup.key(target, String(data.get('owner') ?? ''))
        remember(ticket.id)
        verify(false)
        setCheck(ticket)
        go(2)
      } else if (step === 2 && check && verified) {
        const file = data.get('privateKey')
        if (
          isLive &&
          method === 'key' &&
          (!(file instanceof File) || file.size > 16384 || file.size < 1)
        )
          throw new Error('keyFormat')
        const secret = file instanceof File ? await file.text() : String(data.get('ssh') ?? '')
        const sudoPassword = String(data.get('sudo') ?? '')
        form.reset()
        if (unmounted.current) return
        const { name, country, city, provider, tags, description } = info
        const preview = await services.setup.preview({
          id: check.id,
          fingerprint: check.fingerprint,
          replaceKey: !!changed,
          access: { method, secret, sudoPassword },
          profile: cleanProfile(profile),
          serverId,
          info: serverId ? undefined : { name, country, city, provider, tags, description },
        })
        remember(preview.id)
        setPlan(preview)
        go(3)
      } else if (step === 3 && plan && !plan.issues.length) {
        const confirmReplace = data.has('replaceFirewall')
        if (plan.firewallMode === 'replace' && !confirmReplace) return
        waiting.current = ''
        const job = await services.setup.apply(
          plan.id,
          plan.firewallMode
            ? {
                mode: plan.firewallMode,
                confirmReplace,
              }
            : undefined,
        )
        await client.invalidateQueries({ queryKey: ['setup'] })
        if (!unmounted.current) openDialog({ type: 'report', id: job.plan.id, serverId })
      }
    } catch (e) {
      fail(problem(e))
      if (step >= 2) {
        stop()
        go(1)
      }
    } finally {
      wait(false)
    }
  }
  return (
    <Modal
      title={t(firewallOnly ? 'Access rules' : 'Set up via SSH')}
      onClose={closeDialog}
      className="setup-modal"
    >
      <form
        onSubmit={submit}
        className="stack"
        autoComplete="off"
        onChange={() => fail(undefined)}
        aria-busy={busy}
        noValidate={expired}
      >
        <ol className="setup-nav">
          {labels.map((label, i) => (
            <li
              key={label}
              data-current={step === i}
              aria-current={step === i ? 'step' : undefined}
              data-done={i < step}
            >
              <span>{i < step ? <Check /> : i + 1}</span>
              {t(label)}
            </li>
          ))}
        </ol>
        <div
          ref={body}
          tabIndex={-1}
          role="group"
          inert={busy}
          aria-label={t(labels[step])}
          className="setup-body stack"
        >
          {!isLive && (
            <div className="setup-tip">
              <Info />
              {t('Demo only. No connection, installation or credentials.')}
            </div>
          )}
          {step === 0 && (
            <>
              {retry?.failed && (
                <div className="setup-tip">
                  <ShieldAlert />
                  {t(
                    retry.unconfirmed
                      ? 'First confirm access through the provider console. Verify the host fingerprint, sign in and review a new plan.'
                      : 'Verify the host fingerprint and sign in again. Core will inspect the server before you approve a new plan.',
                  )}
                </div>
              )}
              {!serverId ? (
                <InfoFields setup value={info} change={(p) => edit({ ...info, ...p })} />
              ) : (
                <h3>{info.name}</h3>
              )}
              <div className="setup-section">
                <h3>{t('SSH connection')}</h3>
                <p className="muted text-xs">
                  {t('Ubuntu Server 22.04 or 24.04 LTS · x86-64 or ARM64')}
                </p>
                <div className="form-grid">
                  <Field label={t('Public IP address')}>
                    {isLive ? (
                      <input
                        type={privacy ? 'password' : 'text'}
                        autoComplete="off"
                        required
                        maxLength={45}
                        placeholder="192.0.2.10"
                        value={target.ip}
                        onChange={(e) => patch({ ip: e.target.value })}
                      />
                    ) : serverId ? (
                      <span className="mono">{masked(target.ip, privacy)}</span>
                    ) : (
                      <Select
                        value={ip}
                        options={examples.map((v) => [
                          v.ip,
                          masked(v.ip, privacy) +
                            ' · ' +
                            (v.unconfirmed
                              ? t('Test unconfirmed recovery')
                              : v.rollback
                                ? t('Test rollback')
                                : v.existingUfw
                                  ? t('Existing UFW rules')
                                  : v.release),
                        ])}
                        onChange={(e) => patch({ ip: e.target.value })}
                      />
                    )}
                  </Field>
                  <Field label={t('SSH port')}>
                    <input
                      required
                      type="number"
                      min={1}
                      max={65535}
                      value={target.port || ''}
                      onChange={(e) => patch({ port: Number(e.target.value) })}
                    />
                  </Field>
                  <Field label={t('SSH user')}>
                    <input
                      maxLength={32}
                      required
                      pattern="[a-z_][a-z0-9_\-]*"
                      value={target.user}
                      onChange={(e) => patch({ user: e.target.value })}
                    />
                  </Field>
                  <Field label={t('Authentication')}>
                    <Select
                      options={[
                        ['key', t('SSH key')],
                        ['password', t('Password')],
                      ]}
                      value={method}
                      onChange={(e) => setMethod(e.target.value === 'key' ? 'key' : 'password')}
                    />
                  </Field>
                </div>
              </div>
            </>
          )}
          {(step === 1 || step === 2) && <TargetSummary name={info.name} target={target} />}
          {step === 1 && (
            <>
              <Profile
                value={profile}
                change={(p) => {
                  change(p)
                  fail(undefined)
                }}
                harden={harden}
                firewallOnly={firewallOnly}
              />
              {isLive && (
                <Field label={t('Confirm your EngiCloud password')}>
                  <input type="text" hidden autoComplete="username" readOnly value={owner} />
                  <input
                    required
                    name="owner"
                    type="password"
                    autoComplete="current-password"
                    maxLength={256}
                  />
                </Field>
              )}
            </>
          )}
          {step === 2 && check && (
            <>
              <div className="setup-section">
                <h3 className="row">
                  <Fingerprint />
                  {t('SSH host fingerprint')}
                </h3>
                <div className="mono setup-code">{check.fingerprint}</div>
                {changed && (
                  <div role="alert" className="danger">
                    {t(problem('hostChanged'))}
                    <p className="mono break-words">{check.previous}</p>
                  </div>
                )}
                <label className="setup-check">
                  <input
                    type="checkbox"
                    required
                    checked={verified}
                    onChange={(e) => verify(e.target.checked)}
                  />
                  {t(
                    !isLive
                      ? 'Confirm demo fingerprint'
                      : changed
                        ? 'I verified the replacement key with my provider.'
                        : 'I verified this fingerprint in my provider’s console.',
                  )}
                </label>
              </div>
              {isLive && (
                <>
                  <input type="text" hidden autoComplete="username" readOnly value={target.user} />
                  {method === 'key' ? (
                    <Field label={t('Private key file')}>
                      <input type="file" required disabled={!verified || busy} name="privateKey" />
                      <span className="text-xs">{t(problem('keyFormat'))}</span>
                    </Field>
                  ) : (
                    <Field label={t('SSH password')}>
                      <input
                        required
                        disabled={!verified || busy}
                        name="ssh"
                        type="password"
                        autoComplete="new-password"
                        maxLength={1024}
                      />
                    </Field>
                  )}
                  {target.user !== 'root' && (
                    <Field label={t('sudo password, if required')}>
                      <input
                        name="sudo"
                        disabled={!verified || busy}
                        type="password"
                        autoComplete="new-password"
                        maxLength={512}
                      />
                    </Field>
                  )}
                  <div className="setup-tip">
                    <ShieldCheck />
                    {t(
                      'The SSH worker uses these credentials in memory for this task only. No changes until approval.',
                    )}
                  </div>
                </>
              )}
            </>
          )}
          {step === 3 && plan && <Review plan={plan} selectChoice={selectChoice} />}
          {expired && (
            <p className="danger" role="alert">
              {t(problem('expired'))}
            </p>
          )}
          {unavailable && !setup.isPending && (
            <p className="danger" role="alert">
              {t(window.isSecureContext ? problem('disabled') : 'Use HTTPS to set up servers.')}
            </p>
          )}
          {error && (
            <div role="alert" className="setup-tip danger">
              <ShieldAlert />
              {t(error)}
            </div>
          )}
        </div>
        <div className="actions wrap">
          <Button disabled={busy} onClick={back}>
            {t(step === 0 && !initial ? 'Cancel' : 'Back')}
          </Button>
          {(!plan?.issues.length || expired) && (
            <Submit busy={busy} disabled={unavailable}>
              {t(expired ? 'Retry' : isLive || step !== 3 ? actions[step] : 'Simulate setup')}
            </Submit>
          )}
        </div>
      </form>
    </Modal>
  )
}
