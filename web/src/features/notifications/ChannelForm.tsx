import { useState, type ReactNode } from 'react'
import { Field, Modal, Select, Submit } from '@/components/ui'
import { Button } from '@/components/ui/button'
import { useT, type Key } from '@/locales'
import { isLive } from '@/services/api'
import type { Channel, ChannelInput, Recipient } from '@/services/api/notifications'
import { update, useSetting } from '@/stores/preferences'
import { Filters, Language, Toggle } from './Shared'
import { api, useAction, useDate } from './data'

type Close = { close: () => void }
type Secrets = { currentPassword: string; url?: string; secret?: string }

export function ActionDialog({
  title,
  action,
  submit,
  close,
  children,
  disabled = false,
  destructive = false,
  owner = true,
  message = 'Changes saved',
}: Close & {
  title: string
  action: Key
  submit: (credentials: Secrets) => Promise<unknown>
  children: ReactNode
  disabled?: boolean
  destructive?: boolean
  owner?: boolean
  message?: Key | null
}) {
  const t = useT(),
    { busy, run } = useAction()
  return (
    <Modal
      title={title}
      onClose={() => {
        if (!busy) close()
      }}
      className="nt nt-modal"
    >
      <form
        className="stack"
        autoComplete="off"
        onSubmit={async (e) => {
          e.preventDefault()
          if (disabled || busy) return
          const form = e.currentTarget
          const get = (key: string) => {
            const input = form.elements.namedItem(key)
            if (!(input instanceof HTMLInputElement)) return ''
            const value = input.value
            input.value = ''
            return value
          }
          const currentPassword = get('currentPassword'),
            secret = get('secret'),
            url = get('url').trim()
          if (
            await run(
              () => submit({ currentPassword, ...(secret ? { secret } : {}), ...(url ? { url } : {}) }),
              message ?? undefined,
            )
          )
            close()
        }}
      >
        {children}
        {owner && isLive && (
          <Field label={t('Current owner password')}>
            <input required autoComplete="current-password" type="password" name="currentPassword" />
          </Field>
        )}
        <div className="actions wrap">
          <Button disabled={busy} onClick={close}>
            {t('Cancel')}
          </Button>
          <Submit busy={busy} disabled={disabled} destructive={destructive}>
            {t(action)}
          </Submit>
        </div>
      </form>
    </Modal>
  )
}

function initial(kind: Channel['kind'], locale: Channel['locale'], item?: Channel): ChannelInput {
  const cfg: ChannelInput = {
    kind,
    name: item?.name ?? (kind === 'telegram' ? 'Telegram' : ''),
    enabled: item?.enabled ?? true,
    locale: item?.locale ?? locale,
    events: item?.events ?? [],
    severities: item?.severities ?? [],
    timeoutMs: item?.timeoutMs ?? 10000,
    retries: item?.retries ?? 3,
  }
  if (kind === 'email')
    return {
      ...cfg,
      host: item?.host ?? '',
      port: item?.port ?? 587,
      username: item?.username ?? '',
      from: item?.from ?? '',
      sender: item?.sender ?? '',
      tls: item?.tls ?? 'starttls',
      emails: item?.emails ?? [],
    }
  return cfg
}

function Smtp({ value, set }: { value: ChannelInput; set: (patch: Partial<ChannelInput>) => void }) {
  const t = useT()
  return (
    <div className="form-grid">
      <Field label={t('SMTP host')}>
        <input
          required
          maxLength={254}
          value={value.host}
          onChange={(e) => set({ host: e.target.value })}
        />
      </Field>
      <Field label={t('SMTP port')}>
        <input
          required
          type="number"
          min={1}
          max={65535}
          value={value.port || ''}
          onChange={(e) => set({ port: Number(e.target.value) })}
        />
      </Field>
      <Field label={t('Encryption')}>
        <Select
          value={value.tls}
          options={[
            ['starttls', 'STARTTLS'],
            ['tls', 'TLS'],
          ]}
          onChange={(e) => set({ tls: e.target.value as ChannelInput['tls'] })}
        />
      </Field>
      <Field label={t('Username')}>
        <input
          autoComplete="off"
          required
          maxLength={254}
          value={value.username}
          onChange={(e) => set({ username: e.target.value })}
        />
      </Field>
      <Field label={t('Sender address')}>
        <input
          required
          type="email"
          maxLength={254}
          value={value.from}
          onChange={(e) => set({ from: e.target.value })}
        />
      </Field>
      <Field label={t('Sender name')}>
        <input maxLength={254} value={value.sender} onChange={(e) => set({ sender: e.target.value })} />
      </Field>
      <Field wide label={t('Recipients separated by commas')}>
        <input
          required
          type="email"
          multiple
          value={value.emails?.join(',')}
          onChange={(e) => set({ emails: e.target.value.split(',') })}
        />
      </Field>
    </div>
  )
}

export function ChannelForm({ kind, item, close }: Close & { kind: Channel['kind']; item?: Channel }) {
  const t = useT(),
    locale = useSetting('locale'),
    privacy = useSetting('privacy')
  const [form, setForm] = useState(() => initial(kind, locale, item))
  const set = (patch: Partial<ChannelInput>) => setForm({ ...form, ...patch })
  const [reveal, setReveal] = useState(false)
  const mask = privacy && item && kind === 'email' && !reveal
  const changed =
    kind === 'email' &&
    item &&
    (['host', 'username', 'port', 'tls'] as const).some((k) => form[k] !== item[k])
  const secretName = {
    telegram: 'Telegram bot token',
    email: 'SMTP password',
    webhook: 'Signing secret',
  } as const
  const placeholder = item ? '••••••••' : ''
  const title = kind === 'email' ? 'Email' : kind === 'webhook' ? 'Webhook' : 'Telegram'
  return (
    <ActionDialog
      title={t(item ? 'Edit channel' : 'Add channel') + ' · ' + t(title)}
      close={close}
      action="Save changes"
      submit={async (credentials) => {
        const input = { ...form, name: form.name.trim(), ...credentials }
        if (input.emails) input.emails = [...new Set(input.emails.map((address) => address.trim()))]
        await api.saveChannel(input, item?.id)
        if (!isLive && kind === 'telegram') await update({ telegram: form.enabled })
      }}
    >
      <Toggle label="Enabled" value={form.enabled} set={(enabled) => set({ enabled })} />
      <div className="form-grid">
        <Field label={t('Name')}>
          <input
            required
            pattern=".*\S.*"
            maxLength={160}
            value={form.name}
            onChange={(e) => set({ name: e.target.value })}
          />
        </Field>
        <Language value={form.locale} set={(locale) => set({ locale })} />
      </div>
      {kind === 'email' &&
        (mask ? (
          <Button onClick={() => setReveal(true)}>{t('Reveal SMTP settings')}</Button>
        ) : (
          <Smtp value={form} set={set} />
        ))}
      {isLive ? (
        <div className="stack">
          {kind === 'webhook' && (
            <Field label={t('HTTPS URL')}>
              <input
                required={!item}
                type="password"
                name="url"
                pattern="https://.+"
                maxLength={2048}
                placeholder={placeholder}
                autoComplete="new-password"
              />
            </Field>
          )}
          <Field label={t(secretName[kind])}>
            <input
              type="password"
              required={!item || changed}
              placeholder={placeholder}
              minLength={kind === 'webhook' ? 16 : 1}
              maxLength={4096}
              name="secret"
              autoComplete="new-password"
            />
          </Field>
          {kind === 'webhook' && (
            <p className="text-xs muted">
              {t('Use a public HTTPS destination and a signing secret of at least 16 characters.')}
            </p>
          )}
          {item && (
            <p className="text-xs muted">
              {t(
                changed
                  ? 'Enter the SMTP password again after changing the connection.'
                  : 'Leave masked fields blank to keep saved values.',
              )}
            </p>
          )}
          {item && kind === 'telegram' && (
            <p className="notice">
              {t('Replacing the token disconnects all chats. Pair them again with the new bot.')}
            </p>
          )}
        </div>
      ) : (
        <p className="notice">{t('Simulation only. Use fictional data. No secrets are needed.')}</p>
      )}
      <div className="form-grid">
        <Field label={t('Timeout (ms)')}>
          <input
            type="number"
            min={1000}
            max={30000}
            required
            value={form.timeoutMs || ''}
            onChange={(e) => set({ timeoutMs: Number(e.target.value) })}
          />
        </Field>
        <Field label={t('Retries')}>
          <input
            type="number"
            min={0}
            max={8}
            required
            value={form.retries}
            onChange={(e) => set({ retries: Number(e.target.value) })}
          />
        </Field>
      </div>
      <Filters value={form} set={set} />
      {item && (
        <p className="text-xs muted">
          {t('Saving changes cancels outstanding deliveries for this channel.')}
        </p>
      )}
    </ActionDialog>
  )
}

export function RecipientForm({ row, person, close }: Close & { row: Channel; person: Recipient }) {
  const t = useT(),
    privacy = useSetting('privacy'),
    date = useDate()
  const [form, setForm] = useState(person),
    [mute, setMute] = useState('keep')
  const set = (patch: Partial<Recipient>) => setForm({ ...form, ...patch })
  const [revoke, setRevoke] = useState(false)
  const [reveal, setReveal] = useState(false)
  const hidden = privacy && !reveal
  const title = person.approved ? 'Edit recipient' : 'Review request'
  return (
    <ActionDialog
      title={t(title)}
      close={close}
      action={
        revoke ? (person.approved ? 'Revoke' : 'Decline') : person.approved ? 'Save changes' : 'Approve'
      }
      disabled={hidden}
      destructive={revoke}
      submit={({ currentPassword }) => {
        const { locale, severities, events } = form
        const mutedUntil =
          mute === 'keep' ? person.mutedUntil : mute === '0' ? 0 : Date.now() + Number(mute) * 3600000
        return api.recipient(row.id, person.id, {
          currentPassword,
          approved: !revoke,
          locale,
          severities,
          events,
          mutedUntil,
        })
      }}
    >
      <div className="title-row wrap">
        <h3>
          {row.name} · {hidden ? '•••' : person.name}
        </h3>
        {privacy && (
          <Button size="sm" onClick={() => setReveal(!reveal)}>
            {t(hidden ? 'Reveal chat' : 'Hide chat')}
          </Button>
        )}
      </div>
      {hidden && <p className="notice">{t('Verify the chat identity before changing access.')}</p>}
      {revoke ? (
        <p className="notice">{t('This chat will lose access to the bot and alerts.')}</p>
      ) : (
        <>
          {!person.approved && (
            <p className="notice">
              {t('Approve only a chat you trust. It will have access to infrastructure data.')}
            </p>
          )}
          <div className="form-grid">
            <Language value={form.locale} set={(locale) => set({ locale })} />
            <Field label={t('Mute alerts')}>
              <Select
                value={mute}
                onChange={(e) => setMute(e.target.value)}
                options={[
                  ['keep', person.mutedUntil > Date.now() ? date(person.mutedUntil) : t('Unmuted')],
                  ['0', t('Unmute')],
                  ['1', t('1H')],
                  ['6', t('6H')],
                  ['24', t('24H')],
                ]}
              />
            </Field>
          </div>
          <Filters value={form} set={set} />
          <Button className="self-start danger" onClick={() => setRevoke(true)}>
            {t(person.approved ? 'Revoke access' : 'Decline request')}
          </Button>
        </>
      )}
    </ActionDialog>
  )
}
