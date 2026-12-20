import { useState, useEffect } from 'react'
import { Link } from '@tanstack/react-router'
import { Mail, Plus, Send, Webhook, Pencil, Trash2, MessageCircle } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { IconButton, Modal, Skeleton, Switch } from '@/components/ui'
import { useT, type Key } from '@/locales'
import { update, useSetting } from '@/stores/preferences'
import { isLive } from '@/services/api'
import type { Channel, Recipient } from '@/services/api/notifications'
import { copy } from '@/utils/actions'
import { ActionDialog, ChannelForm, RecipientForm } from './ChannelForm'
import { api, useAction, useChannels, useDate, deliveryReason } from './data'
import { LoadError } from './Shared'

const labels = { telegram: 'Telegram', email: 'Email', webhook: 'Webhook' } as const
const icons = { telegram: Send, email: Mail, webhook: Webhook }

export function Channels() {
  const t = useT()
  const { data, refetch, isError } = useChannels()
  const [add, setAdd] = useState<Channel['kind']>()
  if (!data) return isError ? <LoadError retry={refetch} /> : <Skeleton />
  return (
    <>
      {isError && <LoadError retry={refetch} />}
      <div className="row wrap">
        {(['telegram', 'email', 'webhook'] as const).map((kind) =>
          kind === 'telegram' && data.some((row) => row.kind === kind) ? null : (
            <Button key={kind} onClick={() => setAdd(kind)}>
              <Plus />
              {t(labels[kind])}
            </Button>
          ),
        )}
        <Button asChild variant="ghost">
          <Link to="/notifications" search={{ section: 'history' }}>
            {t('Delivery history')}
          </Link>
        </Button>
      </div>
      {!data.length && (
        <p className="muted">{t('Add a channel to deliver alerts outside the inbox.')}</p>
      )}
      {data.map((row) => (
        <ChannelCard key={row.id} row={row} />
      ))}
      {add && <ChannelForm kind={add} close={() => setAdd(undefined)} />}
    </>
  )
}

type Action = 'edit' | 'delete' | 'test' | 'verify' | 'code' | Recipient
type Pair = { code: string; expiresAt: number }
function ChannelCard({ row }: { row: Channel }) {
  const t = useT(),
    date = useDate(),
    privacy = useSetting('privacy')
  const [action, setAction] = useState<Action>()
  const [pair, setPair] = useState<Pair>()
  const [sample, showSample] = useState(false)
  const [identity, setIdentity] = useState<{ before: string | null; verified: string }>()
  const { busy, run } = useAction()
  const Icon = icons[row.kind]
  const bot = privacy ? '•••' : identity?.before === row.bot ? identity.verified : row.bot
  const telegram = row.kind === 'telegram'
  const count = telegram
    ? row.recipients.filter((r) => r.approved).length
    : row.kind === 'email'
      ? (row.emails?.length ?? 0)
      : 1
  const title: Key = !row.enabled
    ? 'Disabled'
    : row.error
      ? 'Delivery failed'
      : !count
        ? 'No recipients'
        : row.bot
          ? 'Connected'
          : 'Enabled'
  const close = () => setAction(undefined)
  function simulate() {
    void run(async () => {
      await api.test(row.id)
      showSample(true)
    }, 'Demo notification')
  }
  return (
    <article className="stack panel padded">
      <div className="title-row wrap">
        <div className="row wrap">
          <Icon className="accent" />
          <h2>{row.name}</h2>
          <span
            className={
              'badge ' + (!row.enabled ? 'muted' : row.error ? 'danger' : !count ? 'warning' : 'success')
            }
          >
            {t(title)}
          </span>
        </div>
        <div className="row wrap">
          {!isLive && telegram && (
            <Switch
              label={t('Telegram')}
              checked={row.enabled}
              onChange={(enabled) =>
                void run(async () => {
                  await api.saveChannel({ ...row, enabled, currentPassword: '' }, row.id)
                  await update({ telegram: enabled })
                })
              }
            />
          )}
          <Button
            disabled={!row.enabled || !count || busy}
            onClick={() => (isLive ? setAction('test') : simulate())}
          >
            {t(isLive ? 'Test notification' : 'Simulate delivery')}
          </Button>
          <Button onClick={() => setAction('edit')}>
            <Pencil />
            {t('Settings')}
          </Button>
          <IconButton label={t('Delete channel')} onClick={() => setAction('delete')}>
            <Trash2 />
          </IconButton>
        </div>
      </div>
      <dl className="nt-stats">
        <div>
          <dt>{t('Channel')}</dt>
          <dd>
            {t(labels[row.kind])}
            {row.configured && isLive && ' · ••••••••'}
          </dd>
        </div>
        <div>
          <dt>{t('Recipients')}</dt>
          <dd>{count}</dd>
        </div>
        <div>
          <dt>{t('Last delivery')}</dt>
          <dd>{date(row.lastSuccess)}</dd>
        </div>
        <div>
          <dt>{t('Errors')}</dt>
          <dd>{row.errors}</dd>
        </div>
      </dl>
      {row.error && <p className="danger text-sm">{t(deliveryReason(row.error))}</p>}
      {telegram && (
        <>
          <div className="title-row wrap nt-divider">
            <h3 className="row">
              <MessageCircle />
              {bot ?? t('Disconnected')}
            </h3>
            <div className="row wrap">
              <Button
                size="sm"
                disabled={busy}
                onClick={() =>
                  isLive
                    ? setAction('verify')
                    : void run(() => api.verify(row.id, ''), 'Verification simulated')
                }
              >
                {t(isLive ? 'Verify token' : 'Simulate verification')}
              </Button>
              <Button
                size="sm"
                disabled={!row.enabled || busy}
                onClick={() =>
                  isLive ? setAction('code') : void run(() => api.code(row.id, ''), 'Request simulated')
                }
              >
                {t(isLive ? 'Connect chat' : 'Simulate request')}
              </Button>
            </div>
          </div>
          {row.recipients.map((person) => (
            <div key={person.id} className="title-row wrap">
              <span className="row wrap">
                {privacy ? '•••' : person.name}
                <span className="tag">{person.locale.toUpperCase()}</span>
                {!person.approved && <span className="warning">{t('Pending approval')}</span>}
                {person.mutedUntil > Date.now() && (
                  <span className="muted">
                    {t('Muted until')} {date(person.mutedUntil)}
                  </span>
                )}
              </span>
              <Button size="sm" onClick={() => setAction(person)}>
                {t(person.approved ? 'Edit recipient' : 'Review request')}
              </Button>
            </div>
          ))}
        </>
      )}
      {action === 'edit' && <ChannelForm kind={row.kind} item={row} close={close} />}
      {typeof action === 'object' && <RecipientForm row={row} person={action} close={close} />}
      {action === 'delete' && (
        <ActionDialog
          title={t('Delete channel')}
          action="Delete"
          close={close}
          destructive
          submit={async ({ currentPassword }) => {
            await api.removeChannel(row.id, currentPassword)
            if (!isLive && telegram) await update({ telegram: false })
          }}
        >
          <strong>{row.name}</strong>
          <p>
            {t(
              'Saved credentials, chat access and queued deliveries for this channel will be removed. Check any rules and reports that use it.',
            )}
          </p>
        </ActionDialog>
      )}
      {action === 'test' && (
        <ActionDialog
          title={t('Test notification')}
          action="Send test"
          close={close}
          owner={false}
          submit={() => api.test(row.id)}
          message="Delivery queued"
        >
          <strong>{row.name}</strong>
          <p>{t('Send a real test message to all recipients of this channel?')}</p>
        </ActionDialog>
      )}
      {action === 'verify' && (
        <ActionDialog
          title={t('Verify token')}
          action="Verify token"
          close={close}
          submit={async ({ currentPassword }) =>
            setIdentity({ before: row.bot, verified: (await api.verify(row.id, currentPassword)).bot })
          }
          message="Bot verified"
        >
          <p>{bot}</p>
        </ActionDialog>
      )}
      {action === 'code' && (
        <ActionDialog
          title={t('Connect chat')}
          action="Create code"
          close={close}
          submit={async ({ currentPassword }) => setPair(await api.code(row.id, currentPassword))}
          message={null}
        >
          <p>{t('A new code invalidates the previous code. It expires in 10 minutes.')}</p>
        </ActionDialog>
      )}
      {pair && <PairCode pair={pair} bot={bot} close={() => setPair(undefined)} />}
      {!isLive && sample && (
        <Modal title={t('Demo notification')} onClose={() => showSample(false)} className="nt narrow">
          <div className="stack">
            <p className="notice">{t('Demo only. No messages are sent.')}</p>
            <div className="panel padded stack">
              <h3 className="row">
                <Icon />
                {row.name}
              </h3>
              <p>EngiCloud · {t('Test notification')}</p>
              <p className="text-xs muted">{t('Sample alert')}</p>
              <p>{t('Critical')} · Gateway · HTTP 502</p>
            </div>
            <Button asChild>
              <Link to="/notifications" search={{ section: 'history' }}>
                {t('Delivery history')}
              </Link>
            </Button>
          </div>
        </Modal>
      )}
    </article>
  )
}

function PairCode({ pair, bot, close }: { pair: Pair; bot: string | null; close: () => void }) {
  const t = useT(),
    date = useDate()
  const [visible, setVisible] = useState(false)
  useEffect(() => {
    const timer = setTimeout(close, Math.max(0, pair.expiresAt - Date.now()))
    return () => clearTimeout(timer)
  }, [pair.expiresAt, close])
  return (
    <Modal title={t('One-time code')} onClose={close} className="nt narrow">
      <div className="stack">
        <p>{bot}</p>
        <p>
          {t(
            'Send /start followed by this code to the bot in the intended chat. Approve the request here after checking the chat name.',
          )}
        </p>
        <code className="panel padded">{visible ? pair.code : '••••••••'}</code>
        <p className="muted">
          {t('Valid until')} {date(pair.expiresAt)}
        </p>
        <div className="row wrap">
          <Button onClick={() => setVisible(!visible)}>{t(visible ? 'Hide code' : 'Show code')}</Button>
          <Button onClick={() => copy(pair.code)}>{t('Copy code')}</Button>
        </div>
      </div>
    </Modal>
  )
}
