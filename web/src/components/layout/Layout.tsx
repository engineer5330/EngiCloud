import { useConnection } from '@/stores/connection'
import { panelVersion } from '@/services/version'
import { useState, useEffect, type ReactNode } from 'react'
import { Link, useNavigate, useLocation, Outlet } from '@tanstack/react-router'
import {
  Activity,
  Globe,
  CalendarClock,
  Bell,
  Check,
  ChevronRight,
  ChevronsUpDown,
  Cloud,
  Command as CommandIcon,
  PanelLeft,
  House,
  LogOut,
  Moon,
  Monitor,
  Plus,
  Search,
  Server,
  Settings,
  Sun,
  User,
  Menu as Bars,
  Shield,
  Signal,
} from 'lucide-react'
import { Command } from 'cmdk'
import { AnimatePresence, motion } from 'motion/react'
import { Menu, Item, IconButton, Modal } from '@/components/ui'
import { Button } from '@/components/ui/button'
import { useDialogs, closeDialog, openDialog, addServer } from '@/stores/dialogs'
import { useSetting, update } from '@/stores/preferences'
import { useT, type Key } from '@/locales'
import { useTheme, useNoMotion } from '@/hooks/theme'
import { useQuery } from '@tanstack/react-query'
import { useIncidentStats, useServers, useStream } from '@/hooks/data'
import { services, isLive } from '@/services/api'
import { matches, masked } from '@/utils/metrics'
import { AddServer, RemoveServer, ServerForm } from '@/features/servers/forms'
import { Wizard } from '@/features/setup/Wizard'
import { Report } from '@/features/setup/Report'
import { events } from '@/features/incidents/events'
import logo from '@/assets/logo.svg'

const links = [
  ['/', House, 'Overview'],
  ['/servers', Server, 'Servers'],
  ['/monitors', Globe, 'Monitors'],
  ['/incidents', Activity, 'Incidents'],
  ['/notifications', Bell, 'Notifications'],
  ['/maintenance', CalendarClock, 'Maintenance'],
  ['/settings', Settings, 'Settings'],
] as const
const themes = [
  ['dark', Moon, 'Dark'],
  ['light', Sun, 'Light'],
  ['system', Monitor, 'System'],
] as const

function Profile({ full = false }: { full?: boolean }) {
  const name = useSetting('user'),
    email = useSetting('email'),
    t = useT()
  const nav = useNavigate()
  return (
    <Menu
      align={full ? 'start' : 'end'}
      trigger={
        <button aria-label={t('Profile')} className={full ? 'profile' : 'avatar-btn'}>
          <span className="avatar">
            {name
              .split(/\s+/)
              .map((s) => s[0])
              .join('')
              .slice(0, 2)
              .toUpperCase()}
          </span>
          {full && (
            <>
              <span className="profile-name">
                {name}
                <small>{email}</small>
              </span>
              <ChevronsUpDown />
            </>
          )}
        </button>
      }
    >
      <Item onClick={() => nav({ to: '/settings', search: { section: 'account' } })}>
        <User />
        {t('Account')}
      </Item>
      <Item onClick={() => nav({ to: '/settings', search: { section: 'security' } })}>
        <Shield />
        {t('Security')}
      </Item>
      <hr />
      <Item
        onClick={() => {
          if (isLive) return void services.auth.logout()
          services.auth.logout()
          void nav({ to: '/login' })
        }}
      >
        <LogOut />
        {t('Sign out')}
      </Item>
    </Menu>
  )
}
function Notifications() {
  const t = useT(),
    nav = useNavigate()
  const { data } = useQuery({
    queryKey: ['notifications', 'inbox', 'unread', '', 1],
    queryFn: () => services.notifications.inbox('unread', '', 1),
    throwOnError: false,
    refetchInterval: 30000,
  })
  const recent = data?.items.slice(0, 5) ?? []
  return (
    <Menu
      className="notifications"
      trigger={
        <Button size="icon" variant="ghost" aria-label={t('Notifications')} className="relative">
          <Bell />
          {!!recent.length && <i className="unread" />}
        </Button>
      }
    >
      <h3>{t('Notifications')}</h3>
      {recent.length ? (
        recent.map((e) => (
          <Item key={e.id} onClick={() => nav({ to: '/incidents', search: { incident: e.incidentId } })}>
            <i className={'dot ' + e.severity} />
            {e.name || t('Core')} · {t(events[e.eventType] ?? 'Event')}
            {e.phase === 'resolved' ? ' · ' + t('Resolved') : ''}
          </Item>
        ))
      ) : (
        <p className="muted p-2">{t('No new notifications')}</p>
      )}
      <hr />
      <Item onClick={() => nav({ to: '/notifications' })}>
        {t('Notification center')}
        <ChevronRight className="ml-auto" />
      </Item>
      <Item onClick={() => nav({ to: '/incidents' })}>
        {t('View all incidents')}
        <ChevronRight className="ml-auto" />
      </Item>
    </Menu>
  )
}
function Palette() {
  const [q, set] = useState('')
  const t = useT(),
    nav = useNavigate(),
    privacy = useSetting('privacy')
  const servers = useServers().data ?? []
  const act = (label: string, icon: ReactNode, action: () => void) => (
    <Command.Item
      value={label}
      key={label}
      onSelect={() => {
        closeDialog()
        action()
      }}
    >
      {icon}
      {label}
    </Command.Item>
  )
  const include = (label: string) => label.toLowerCase().includes(q.trim().toLowerCase())
  return (
    <Modal title={t('Search')} className="palette" onClose={closeDialog}>
      <Command shouldFilter={false} label={t('Search')} loop>
        <div className="palette-input">
          <Search />
          <Command.Input
            autoFocus
            value={q}
            onValueChange={set}
            placeholder={t('Search servers and commands…')}
          />
        </div>
        <Command.List>
          <Command.Empty>{t('No results found')}</Command.Empty>
          <Command.Group heading={t('Servers')}>
            {servers
              .filter((s) => matches(s, q, privacy))
              .map((s) => (
                <Command.Item
                  key={s.id}
                  value={s.id}
                  onSelect={() => {
                    closeDialog()
                    void nav({ to: '/servers/$id', params: { id: s.id } })
                  }}
                >
                  <Server />
                  {s.name}
                  <span className="mono muted ml-auto">{masked(s.ip, privacy)}</span>
                </Command.Item>
              ))}
          </Command.Group>
          <Command.Group heading={t('Commands')}>
            {links
              .filter(([, , k]) => include(t(k)))
              .map(([to, Icon, k]) => act(t(k), <Icon />, () => nav({ to })))}
            {include(t('Add server')) && act(t('Add server'), <Plus />, addServer)}
            {include(t('Toggle privacy mode')) &&
              act(t('Toggle privacy mode'), <Shield />, () => update({ privacy: !privacy }))}
            {themes
              .filter(([, , k]) => include(t(k)))
              .map(([theme, Icon, k]) => act(t(k), <Icon />, () => update({ theme })))}
          </Command.Group>
        </Command.List>
        <footer>
          <span>↑ ↓ {t('Navigate')}</span>
          <span>↵ {t('Select')}</span>
        </footer>
      </Command>
    </Modal>
  )
}
function Dialogs() {
  const current = useDialogs((s) => s.dialog)
  switch (current?.type) {
    case 'search':
      return <Palette />
    case 'add':
      return <AddServer initial={current.initial} />
    case 'setup':
      return <Wizard {...current} />
    case 'report':
      return <Report {...current} />
    case 'edit':
      return <ServerForm modal server={current.server} />
    case 'delete':
      return <RemoveServer server={current.server} />
    default:
      return null
  }
}
function Sidebar({ hide }: { hide: () => void }) {
  const t = useT(),
    title = useSetting('title')
  const connection = useConnection((s) => s.state)
  const active = useIncidentStats().data?.active ?? 0
  return (
    <>
      <Link className="brand" to="/" onClick={hide}>
        <img src={logo} alt="EngiCloud" />
        <span>{title}</span>
      </Link>
      <nav aria-label={t('Navigation')}>
        {links.map(([to, Icon, k]) => (
          <Link
            key={to}
            to={to}
            activeOptions={{ exact: to === '/' }}
            aria-label={t(k)}
            title={t(k)}
            onClick={hide}
          >
            <Icon />
            <span>{t(k)}</span>
            {to === '/incidents' && active > 0 && <b>{active}</b>}
          </Link>
        ))}
      </nav>
      <div className="side-bottom">
        <div className="connection-status" title={t(connection)}>
          <Signal className={connection === 'Connected' ? 'success' : 'warning'} />
          <span>{t(connection)}</span>
          <small>v{panelVersion}</small>
        </div>
        <Profile full />
      </div>
    </>
  )
}
function Header({ show }: { show: () => void }) {
  const t = useT(),
    path = useLocation().pathname,
    theme = useSetting('theme'),
    actual = useTheme()
  const connection = useConnection((s) => s.state)
  const collapsed = useSetting('collapsed')
  const key: Key =
    links.find(([url]) => (url === '/' ? path === url : path.startsWith(url)))?.[2] ?? 'Overview'
  const server = useServers().data?.find((s) => path === '/servers/' + s.id)
  return (
    <header className="topbar">
      <IconButton
        className="desktop-only"
        label={t(collapsed ? 'Expand sidebar' : 'Collapse sidebar')}
        onClick={() => update({ collapsed: !collapsed })}
      >
        <PanelLeft />
      </IconButton>
      <IconButton className="mobile-only" label={t('Open menu')} onClick={show}>
        <Bars />
      </IconButton>
      <div className="breadcrumbs">
        <Link to="/">
          <Cloud />
          {t('Infrastructure')}
        </Link>
        <ChevronRight />
        {server ? (
          <>
            <Link to="/servers">{t('Servers')}</Link>
            <ChevronRight />
            <span>{server.name}</span>
          </>
        ) : (
          <span>{t(key)}</span>
        )}
      </div>
      <div className="top-actions">
        <button
          className="global-search"
          aria-label={t('Open search')}
          onClick={() => openDialog({ type: 'search' })}
        >
          <Search />
          <span>{t('Search…')}</span>
          <kbd>
            <CommandIcon /> K
          </kbd>
        </button>
        <span
          className={'live core-state ' + (connection === 'Connected' ? '' : 'interrupted')}
          title={t(connection)}
          aria-label={t(connection)}
        >
          <i className="dot" />
          <span>{t(isLive ? connection : 'Live')}</span>
        </span>
        <div className="header-icons">
          <Notifications />
          <Menu
            trigger={
              <Button size="icon" variant="ghost" aria-label={t('Change theme')}>
                {actual === 'dark' ? <Sun /> : <Moon />}
              </Button>
            }
          >
            {themes.map(([value, Icon, k]) => (
              <Item key={value} onClick={() => update({ theme: value })}>
                <Icon />
                {t(k)}
                {theme === value && <Check className="ml-auto" />}
              </Item>
            ))}
          </Menu>
          <Profile />
        </div>
      </div>
    </header>
  )
}
export default function Layout() {
  const noMotion = useNoMotion()
  const [drawer, show] = useState(false)
  const collapsed = useSetting('collapsed'),
    t = useT(),
    location = useLocation()
  const connection = useConnection((s) => s.state)
  useStream()
  useEffect(() => show(false), [location])
  useEffect(() => {
    function keyboard(e: KeyboardEvent) {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault()
        if (useDialogs.getState().dialog?.type === 'search') closeDialog()
        else if (!document.querySelector('[role=dialog]')) {
          show(false)
          openDialog({ type: 'search' })
        }
      }
    }
    window.addEventListener('keydown', keyboard)
    return () => window.removeEventListener('keydown', keyboard)
  }, [])
  return (
    <div className={'shell' + (collapsed ? ' collapsed' : '')}>
      <aside className="sidebar">
        <Sidebar hide={() => show(false)} />
      </aside>
      {drawer && (
        <Modal title={t('Navigation')} className="drawer" onClose={() => show(false)}>
          <Sidebar hide={() => show(false)} />
        </Modal>
      )}
      <div className="workspace">
        <Header show={() => show(true)} />
        <main>
          {(connection === 'Stale data' || connection === 'Connection lost') && (
            <div className="notice warning mb-4" role="status">
              {t(connection)} · {t('Showing the last successful response from Core.')}
            </div>
          )}
          {noMotion ? (
            <div>
              <Outlet />
            </div>
          ) : (
            <AnimatePresence mode="wait" initial={false}>
              <motion.div
                key={location.pathname}
                initial={{ opacity: 0.5, y: 2 }}
                animate={{ opacity: 1, y: 0 }}
                transition={{ duration: 0.13 }}
              >
                <Outlet />
              </motion.div>
            </AnimatePresence>
          )}
        </main>
      </div>
      <Dialogs />
    </div>
  )
}
