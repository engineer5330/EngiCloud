import { useNavigate, useSearch } from '@tanstack/react-router'
import { useT } from '@/locales'
import { isLive } from '@/services/api'
import { Channels } from './Channels'
import { Inbox, History } from './Inbox'
import { Rules, QuietHours, Reports } from './Routing'
import './notifications.css'

const tabs = [
  ['inbox', 'Inbox', Inbox],
  ['channels', 'Channels', Channels],
  ['rules', 'Rules', Rules],
  ['history', 'Delivery history', History],
  ['quiet', 'Quiet hours', QuietHours],
  ['reports', 'Reports', Reports],
] as const

export default function Notifications() {
  const t = useT()
  const { section } = useSearch({ from: '/layout/notifications' })
  const navigate = useNavigate({ from: '/notifications' })
  const [current, , Content] = tabs.find(([id]) => id === section) ?? tabs[0]
  return (
    <div className="stack nt">
      <div className="title-row wrap">
        <h1>{t('Notifications')}</h1>
        {!isLive && <span className="muted text-xs">{t('Demo only. No messages are sent.')}</span>}
      </div>
      <div className="tabs-row">
        <nav className="tabs" aria-label={t('Notifications')}>
          {tabs.map(([id, label]) => (
            <button
              type="button"
              key={id}
              aria-pressed={current === id}
              onClick={() => navigate({ search: { section: id } })}
            >
              {t(label)}
            </button>
          ))}
        </nav>
      </div>
      <Content />
    </div>
  )
}

export function ChannelSettings() {
  const t = useT()
  return (
    <section className="stack nt">
      <h2>{t('Delivery channels')}</h2>
      {!isLive && <p className="notice">{t('Demo only. No messages are sent.')}</p>}
      <Channels />
    </section>
  )
}
