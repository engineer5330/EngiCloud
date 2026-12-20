import { ThresholdFields } from './Thresholds'
import Diagnostics from './Diagnostics'
import { panelVersion } from '@/services/version'
import { useState, type ReactNode, type FormEvent } from 'react'
import { useSearch, useNavigate } from '@tanstack/react-router'
import { toast } from 'sonner'
import {
  Bell,
  Activity,
  Monitor,
  KeyRound,
  Shield,
  SlidersHorizontal,
  Info,
  Palette,
  User,
  Plus,
  ExternalLink,
} from 'lucide-react'
import { Button } from '@/components/ui/button'
import { Modal, Confirm, Field, Select, Switch, Segments, Submit } from '@/components/ui'
import { Pairs } from '@/components/ui/DataTable'
import { usePreferences, update } from '@/stores/preferences'
import { useT, type Key } from '@/locales'
import type { Settings as Preferences } from '@/types'
import { services, isLive } from '@/services/api'
import { reportError } from '@/utils/actions'
import logo from '@/assets/logo.svg'

const sections = [
  ['general', 'General', SlidersHorizontal],
  ['appearance', 'Appearance', Palette],
  ['notifications', 'Notifications', Bell],
  ['account', 'Account', User],
  ['security', 'Security', Shield],
  ['diagnostics', 'Core diagnostics', Activity],
  ['about', 'About', Info],
] as const
const zones = Array.from(
  new Set([
    'UTC',
    Intl.DateTimeFormat().resolvedOptions().timeZone,
    ...Intl.supportedValuesOf('timeZone'),
  ]),
)
type Toggle = {
  [K in keyof Preferences]-?: Preferences[K] extends boolean ? K : never
}[keyof Preferences]
function ToggleRow({ name, label, hint }: { name: Toggle; label: Key; hint?: Key }) {
  const t = useT(),
    checked = usePreferences((s) => s.settings[name])
  return (
    <div className="setting-row">
      <div>
        {t(label)}
        {hint && <p className="muted text-xs mt-1">{t(hint)}</p>}
      </div>
      <Switch
        label={t(label)}
        checked={checked}
        onChange={(value) => update({ [name]: value }).catch(reportError)}
      />
    </div>
  )
}
function Section({ label, children }: { label: Key; children: ReactNode }) {
  const t = useT()
  return (
    <section className="panel padded stack">
      <h2>{t(label)}</h2>
      {children}
    </section>
  )
}
function General() {
  const t = useT(),
    prefs = usePreferences((s) => s.settings)
  const [form, set] = useState(prefs)
  async function save(e: FormEvent) {
    e.preventDefault()
    const { title, locale, timezone, dateFormat, units, interval } = form
    try {
      await update({ title: title.trim(), locale, timezone, dateFormat, units, interval })
      toast.success(t('Changes saved'))
    } catch {
      reportError()
    }
  }
  return (
    <Section label="General">
      <form className="stack" onSubmit={save}>
        <div className="form-grid">
          <Field wide label={t('Panel name')}>
            <input
              required
              maxLength={32}
              pattern=".*\S.*"
              value={form.title}
              onChange={(e) => set({ ...form, title: e.target.value })}
            />
          </Field>
          <Field label={t('Language')}>
            <Select
              value={form.locale}
              options={[
                ['en', 'English'],
                ['ru', 'Русский'],
              ]}
              onChange={(e) => set({ ...form, locale: e.target.value as Preferences['locale'] })}
            />
          </Field>
          <Field label={t('Time zone')}>
            <Select
              options={zones}
              value={form.timezone}
              onChange={(e) => set({ ...form, timezone: e.target.value })}
            />
          </Field>
          <Field label={t('Date format')}>
            <Select
              value={form.dateFormat}
              options={[
                ['iso', 'YYYY-MM-DD'],
                ['dmy', 'DD.MM.YYYY'],
                ['mdy', 'MM/DD/YYYY'],
              ]}
              onChange={(e) => set({ ...form, dateFormat: e.target.value as Preferences['dateFormat'] })}
            />
          </Field>
          <Field label={t('Network units')}>
            <Select
              value={form.units}
              options={[
                ['bytes', t('Bytes per second')],
                ['bits', t('Bits per second')],
              ]}
              onChange={(e) => set({ ...form, units: e.target.value as Preferences['units'] })}
            />
          </Field>
          <Field label={t('Refresh interval')}>
            <Select
              value={form.interval}
              options={[5, 10, 15, 30, 60].map<[string, string]>((n) => [String(n), n + ' ' + t('s')])}
              onChange={(e) => set({ ...form, interval: Number(e.target.value) })}
            />
          </Field>
        </div>
        <div className="actions">
          <Submit>{t('Save changes')}</Submit>
        </div>
      </form>
    </Section>
  )
}
function Appearance() {
  const prefs = usePreferences((s) => s.settings),
    t = useT()
  return (
    <Section label="Appearance">
      <div className="setting-row wrap">
        {t('Theme')}
        <Segments
          options={['dark', 'light', 'system'] as const}
          value={prefs.theme}
          onChange={(theme) => update({ theme })}
          label={(key) => t(({ dark: 'Dark', light: 'Light', system: 'System' } as const)[key])}
        />
      </div>
      <ToggleRow name="compact" label="Compact mode" />
      <ToggleRow name="collapsed" label="Collapsed sidebar" />
      <div className="setting-row wrap">
        {t('Default server view')}
        <Segments
          options={['table', 'grid'] as const}
          value={prefs.view}
          onChange={(view) => update({ view })}
          label={(k) => t(k === 'table' ? 'Table view' : 'Grid view')}
        />
      </div>
      <ToggleRow
        name="privacy"
        label="Privacy mode"
        hint="Mask IP addresses throughout the dashboard."
      />
    </Section>
  )
}
function Notifications() {
  const prefs = usePreferences((s) => s.settings),
    t = useT()
  const [form, set] = useState(prefs)
  const channels = [
    prefs.telegram ? 'Telegram' : '',
    prefs.emailAlerts ? t('Email') : '',
    prefs.webhook ? t('Webhooks') : '',
  ].filter(Boolean)
  async function save(e: FormEvent) {
    e.preventDefault()
    const { thresholds, delay } = form
    try {
      await update({
        thresholds,
        cpu: thresholds?.cpu?.warning ?? form.cpu,
        memory: thresholds?.memory?.warning ?? form.memory,
        disk: thresholds?.disk?.warning ?? form.disk,
        delay,
      })
      toast.success(t('Changes saved'))
    } catch {
      reportError()
    }
  }
  return (
    <>
      {isLive ? (
        <p className="notice">{t('Notifications appear in the dashboard.')}</p>
      ) : (
        <Section label="Delivery channels">
          <p className="notice">{t('Demo only. No messages are sent.')}</p>
          <ToggleRow name="telegram" label="Telegram" />
          <ToggleRow name="emailAlerts" label="Email" />
          <ToggleRow name="webhook" label="Webhooks" />
          <Button
            className="self-start"
            onClick={() =>
              channels.length
                ? toast(t('Demo notification'), { description: channels.join(' · ') })
                : toast.info(t('Enable a channel to test delivery.'))
            }
          >
            <Bell />
            {t('Test notification')}
          </Button>
        </Section>
      )}
      <Section label="Thresholds">
        <form className="stack" onSubmit={save}>
          <ThresholdFields
            rules={form.thresholds}
            onChange={(thresholds) => set({ ...form, thresholds })}
          />
          <Field label={t('Notification delay (seconds)')}>
            <input
              type="number"
              required
              min={0}
              max={3600}
              value={Number.isFinite(form.delay) ? form.delay : ''}
              onChange={(e) => set({ ...form, delay: e.currentTarget.valueAsNumber })}
            />
          </Field>
          <div className="actions">
            <Submit>{t('Save changes')}</Submit>
          </div>
        </form>
      </Section>
    </>
  )
}
function Account() {
  const prefs = usePreferences((s) => s.settings),
    t = useT()
  async function profile(e: FormEvent<HTMLFormElement>) {
    e.preventDefault()
    const data = new FormData(e.currentTarget)
    try {
      await update({ user: String(data.get('user')).trim(), email: String(data.get('mail')).trim() })
      toast.success(t('Changes saved'))
    } catch {
      reportError()
    }
  }
  async function password(e: FormEvent<HTMLFormElement>) {
    e.preventDefault()
    const form = e.currentTarget,
      data = new FormData(form)
    if (data.get('first') !== data.get('second')) return toast.error(t('Passwords do not match'))
    try {
      await services.auth.changePassword(String(data.get('first')), String(data.get('current') ?? ''))
      form.reset()
      toast.success(t(isLive ? 'Password changed' : 'Password change simulated'))
    } catch (err) {
      if (err instanceof Error && err.message === '403')
        return toast.error(t('Check your dashboard password.'))
      reportError()
    }
  }
  return (
    <>
      <Section label="Account">
        <form className="stack" onSubmit={profile}>
          <div className="form-grid">
            <Field label={t('Username')}>
              <input name="user" maxLength={48} required pattern=".*\S.*" defaultValue={prefs.user} />
            </Field>
            <Field label={t('Email')}>
              <input name="mail" type="email" required defaultValue={prefs.email} />
            </Field>
          </div>
          <div className="actions">
            <Submit>{t('Save changes')}</Submit>
          </div>
        </form>
      </Section>
      <Section label="Change password">
        <p className="notice">
          {t(
            isLive
              ? 'At least 12 characters'
              : 'Use a sample password of at least 8 characters. It will be discarded.',
          )}
        </p>
        <form onSubmit={password} autoComplete="off">
          {isLive && (
            <Field label={t('Confirm your EngiCloud password')}>
              <input type="text" hidden readOnly autoComplete="username" value={prefs.email} />
              <input
                name="current"
                type="password"
                autoComplete="current-password"
                required
                maxLength={256}
              />
            </Field>
          )}
          <div className="form-grid">
            <Field label={t('New password')}>
              <input
                name="first"
                type="password"
                autoComplete="new-password"
                required
                minLength={isLive ? 12 : 8}
                maxLength={256}
              />
            </Field>
            <Field label={t('Confirm password')}>
              <input
                name="second"
                type="password"
                autoComplete="new-password"
                required
                minLength={isLive ? 12 : 8}
                maxLength={256}
              />
            </Field>
          </div>
          <div className="actions">
            <Submit>{t('Change password')}</Submit>
          </div>
        </form>
      </Section>
    </>
  )
}
function Security() {
  const prefs = usePreferences((s) => s.settings),
    t = useT()
  const [create, set] = useState(false),
    [remove, revoke] = useState<{ type: 'tokens' | 'sessions'; name: string }>()
  if (isLive)
    return (
      <Section label="Security">
        <div className="setting-row">
          <span className="row">
            <Monitor />
            {t('This browser')}
          </span>
          <span className="badge online">{t('Current session')}</span>
        </div>
        <p className="muted">
          {t('Active for up to 12 hours. Changing your password ends other sessions.')}
        </p>
        <Button className="self-start" onClick={() => services.auth.logout()}>
          {t('Sign out')}
        </Button>
      </Section>
    )
  function entry(name: string, type: 'tokens' | 'sessions') {
    return (
      <div className="setting-row" key={name}>
        <div className="row break-words">
          {type === 'tokens' ? <KeyRound /> : <Monitor />}
          <span>{name}</span>
        </div>
        <Button size="sm" onClick={() => revoke({ type, name })}>
          {t('Revoke')}
        </Button>
      </div>
    )
  }
  async function token(e: FormEvent<HTMLFormElement>) {
    e.preventDefault()
    const name = String(new FormData(e.currentTarget).get('name')).trim()
    if (prefs.tokens.includes(name)) return toast.error(t('Token name already exists'))
    try {
      await update({ tokens: [...prefs.tokens, name] })
      set(false)
      toast.success(t('Demo token') + ' · ' + name)
    } catch {
      reportError()
    }
  }
  return (
    <>
      <Section label="Security">
        <p className="notice">{t('Security controls are simulated. No real credentials are issued.')}</p>
        <ToggleRow
          name="twoFactor"
          label="Two-factor authentication"
          hint="Demo settings only. No two-factor code is required at sign-in."
        />
      </Section>
      <Section label="Active sessions">
        <div className="setting-row">
          <span className="row">
            <Monitor />
            {t('This browser')}
          </span>
          <span className="badge online">{t('Current session')}</span>
        </div>
        {prefs.sessions.map((s) => entry(s, 'sessions'))}
      </Section>
      <Section label="API tokens">
        {prefs.tokens.length ? (
          prefs.tokens.map((s) => entry(s, 'tokens'))
        ) : (
          <p className="muted">{t('No tokens yet')}</p>
        )}
        <Button className="self-start" onClick={() => set(true)}>
          <Plus />
          {t('Create token')}
        </Button>
      </Section>
      {create && (
        <Modal
          title={t('Create token')}
          description={t('Security controls are simulated. No real credentials are issued.')}
          onClose={() => set(false)}
        >
          <form onSubmit={token}>
            <Field label={t('Token name')}>
              <input name="name" maxLength={50} required pattern=".*\S.*" />
            </Field>
            <div className="actions">
              <Submit>{t('Create')}</Submit>
            </div>
          </form>
        </Modal>
      )}
      {remove && (
        <Confirm
          title={t(remove.type === 'tokens' ? 'Revoke token' : 'Revoke session')}
          description={remove.name}
          action={t('Revoke')}
          onClose={() => revoke(undefined)}
          onConfirm={async () => {
            try {
              await update({ [remove.type]: prefs[remove.type].filter((s) => s !== remove.name) })
              revoke(undefined)
            } catch {
              reportError()
            }
          }}
        />
      )}
    </>
  )
}
function About() {
  const t = useT()
  return (
    <Section label="About">
      <div className="brand">
        <img src={logo} alt="" />
        EngiCloud
      </div>
      <Pairs
        pairs={[
          ['Web Panel', panelVersion],
          ['Data source', isLive ? 'EngiCloud Core' : t('Local simulation')],
          ['Platform', navigator.platform],
          ['Time zone', Intl.DateTimeFormat().resolvedOptions().timeZone],
        ]}
      />
      <div className="row wrap">
        <Button asChild>
          <a href="https://github.com/engineer5330/EngiCloud" target="_blank" rel="noreferrer">
            GitHub
            <ExternalLink />
          </a>
        </Button>
        <Button asChild>
          <a
            href="https://github.com/engineer5330/EngiCloud/tree/main/docs"
            target="_blank"
            rel="noreferrer"
          >
            {t('Documentation')}
            <ExternalLink />
          </a>
        </Button>
      </div>
    </Section>
  )
}
export default function Settings() {
  const t = useT(),
    nav = useNavigate(),
    { section } = useSearch({ from: '/layout/settings' })
  const key = sections.find((s) => s[0] === section)?.[0] ?? 'general'
  const Content = {
    general: General,
    appearance: Appearance,
    notifications: Notifications,
    account: Account,
    security: Security,
    diagnostics: Diagnostics,
    about: About,
  }[key]
  return (
    <div className="stack">
      <h1>{t('Settings')}</h1>
      <div className="settings-frame">
        <div className="settings-nav">
          {sections.map(([id, label, Icon]) => (
            <button
              key={id}
              aria-pressed={key === id}
              onClick={() => nav({ to: '/settings', search: { section: id } })}
            >
              <Icon />
              {t(label)}
            </button>
          ))}
        </div>
        <div className="stack">
          <Content />
        </div>
      </div>
    </div>
  )
}
