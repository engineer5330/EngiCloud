import { siteUpdateSimulation } from './siteUpdate'
import { isActive } from '@/utils/schedule'
import { unitSimulation } from './services'
import { monitorSimulation, stats } from './monitors'
import { mockNotifications } from './notifications'
import type { TimelineEntry } from '@/types'
import type { Maintenance } from '../api/maintenance'
import { panelVersion } from '../version'
import { detailedSeries, detailedSnapshot, dailyTraffic } from './details'
import { availability } from '@/features/incidents/availability'
import { setupSimulation } from './setup'
import { running, type SetupJob } from '../api/setup'
import type { Services } from '../api/contracts'
import type { Incident, Server, ServerInfo, Settings, Traffic } from '@/types'
import { defaults, models, seedEvents, seedServers } from './seed'
import { history, snapshot, volume } from './simulator'
import { boundaries, report } from './periods'

interface Database {
  monitoring?: Incident[]
  maintenance?: { serverId: string; started: number; ended?: number }[]
  jobs?: SetupJob[]
  servers: Server[]
  events: Incident[]
  settings: Settings
  next: number
}
const key = 'engicloud:monitor:1'
function load(): Database {
  const now = Date.now()
  try {
    const raw = typeof window === 'undefined' ? null : window.localStorage.getItem(key)
    if (raw) {
      const db = JSON.parse(raw) as Database
      if (Array.isArray(db.servers) && Array.isArray(db.events) && db.settings && db.next) return db
    }
  } catch {
    /* Fall back to in-memory demo when storage is unavailable. */
  }
  return { servers: seedServers(now), events: seedEvents(now), settings: defaults, next: 9 }
}
export function createMock(): Services {
  let db = load()
  let now = Date.now()
  const save = (update: Partial<Database>) => {
    db = { ...db, ...update }
    try {
      if (typeof window !== 'undefined') window.localStorage.setItem(key, JSON.stringify(db))
    } catch {
      /* Memory-only session. */
    }
  }
  const comments = new Map<string, TimelineEntry[]>()
  let sequence = 0
  let windows: Maintenance[] = [
    {
      id: 'demo',
      name: 'Edge upgrade',
      description: '',
      servers: ['jp-01'],
      services: [],
      monitors: [],
      tags: [],
      start: now - 3600000,
      end: now + 3600000,
      timezone: 'UTC',
      repeat: 'once',
      suppress: true,
      exclude: true,
      active: true,
    },
  ]
  const active = (window: Maintenance) => isActive(window, Date.now())
  const units = unitSimulation(now, (id) => !!get(id).offlineAt)
  const monitors = monitorSimulation(
    now,
    (m) =>
      windows.some(
        (w) =>
          active(w) && (w.monitors.includes(m.id) || w.tags.some((tag) => m.config.tags.includes(tag))),
      ),
    () => db.events,
  )
  const started = now
  save({
    monitoring: db.monitoring ?? db.events.filter((e) => e.type === 'offline'),
    maintenance:
      db.maintenance ??
      db.servers.filter((s) => s.maintenance).map((s) => ({ serverId: s.id, started: now })),
  })
  function get(id: string) {
    const server = db.servers.find((s) => s.id === id)
    if (!server) throw new Error('Unknown server')
    return server
  }
  const counters = new Map<string, { start: number; through: number; value: Traffic }>()
  function month(s: Server, start: number) {
    const prev = counters.get(s.id)
    const resume = prev && prev.start === start && prev.through <= now
    const amount = volume(s, resume ? prev.through : start, now)
    if (resume) {
      amount.rx += prev.value.rx
      amount.tx += prev.value.tx
    }
    counters.set(s.id, { start, through: now, value: amount })
    return amount
  }
  let authenticated = true
  try {
    authenticated =
      typeof window === 'undefined' || window.sessionStorage.getItem('engicloud:logout') !== '1'
  } catch {
    /* Session only. */
  }
  function create(info: ServerInfo, address?: string) {
    const seed = db.next
    const created = Date.now()
    now = created
    const server: Server = {
      ...info,
      id: 'node-' + seed,
      seed,
      ip: address ?? '192.0.2.' + (100 + (seed % 154)),
      ram: 16,
      disk: 320,
      cores: 4,
      model: info.arch === 'aarch64' ? 'Ampere Altra' : models[seed % 4],
      frequency: 2.8,
      status: 'online',
      since: created,
      boot: created,
      notifications: true,
      quota: { gb: 10000, day: 1, direction: 'total' },
      maintenance: false,
    }
    const event: Incident = {
      id: 'connected-' + seed,
      serverId: server.id,
      type: 'online',
      severity: 'info',
      started: created,
      ended: created,
      status: 'resolved',
    }
    save({ servers: [server, ...db.servers], next: seed + 1, events: [event, ...db.events] })
    return server
  }
  function trackMaintenance(servers: Server[], jobs: SetupJob[] = []) {
    const intervals = db.maintenance ?? []
    const at = Date.now()
    for (const server of servers) {
      const active =
        server.maintenance || jobs.some((job) => running(job) && job.plan.serverId === server.id)
      const open = intervals.find((m) => m.serverId === server.id && !m.ended)
      if (active && !open) intervals.push({ serverId: server.id, started: at })
      if (!active && open) open.ended = at
    }
    return intervals
  }
  function displayServer(server: Server): Server {
    const setupMaintenance = db.jobs?.some((j) => running(j) && j.plan.serverId === server.id) ?? false
    const scheduledMaintenance = windows.some(
      (w) =>
        active(w) && (w.servers.includes(server.id) || server.tags.some((tag) => w.tags.includes(tag))),
    )
    const status =
      server.maintenance || setupMaintenance || scheduledMaintenance
        ? 'maintenance'
        : server.offlineAt
          ? 'offline'
          : db.events.some(
                (e) => e.serverId === server.id && e.severity === 'critical' && e.status !== 'resolved',
              )
            ? 'critical'
            : db.events.some((e) => e.serverId === server.id && e.status !== 'resolved')
              ? 'warning'
              : 'online'
    const reasons = db.events.filter((e) => e.serverId === server.id && e.status !== 'resolved')
    return {
      ...server,
      setupMaintenance,
      scheduledMaintenance,
      serviceSummary: units.summary(server.id),
      status,
      reasons,
      lastReportAt: server.offlineAt ?? now,
      agentCompatible: true,
      agentUpdate: server.seed === 5,
    }
  }
  return {
    siteUpdate: siteUpdateSimulation(),
    monitors,
    units: units.api,
    notifications: mockNotifications(
      () => db.events,
      () => db.servers,
      () => db.settings.locale,
      () => db.settings.telegram,
    ),
    maintenance: {
      async list() {
        return windows.map((w) => ({ ...w, active: active(w) }))
      },
      async save(input, id = 'window-' + ++sequence) {
        windows = [{ ...input, id, active: false }, ...windows.filter((w) => w.id !== id)]
        return { id }
      },
      async remove(id) {
        windows = windows.filter((w) => w.id !== id)
      },
    },
    setup: setupSimulation(
      () => db,
      (jobs) => {
        const active = new Set(jobs.filter(running).map((j) => j.plan.serverId))
        const events = db.events.map((e): Incident =>
          active.has(e.serverId) && e.source !== 'service' && e.status !== 'resolved'
            ? { ...e, status: 'resolved', ended: Date.now() }
            : e,
        )
        save({ jobs, events, maintenance: trackMaintenance(db.servers, jobs) })
      },
      (info, target, release) =>
        create({ ...info, os: 'Ubuntu ' + release + ' LTS', arch: 'x86_64' }, target.ip),
    ),
    servers: {
      async list() {
        return db.servers.map(displayServer)
      },
      async create(info) {
        return create(info)
      },
      async update(id, config) {
        const old = get(id)
        const server: Server = { ...old, ...config, status: old.status, setupMaintenance: undefined }
        const servers = db.servers.map((s) => (s.id === id ? server : s))
        save({ maintenance: trackMaintenance(servers, db.jobs), servers })
        return displayServer(server)
      },
      async remove(id) {
        get(id)
        if (db.jobs?.some((j) => j.plan.serverId === id && running(j))) throw new Error('busy')
        save({
          monitoring: db.monitoring?.filter((e) => e.serverId !== id),
          maintenance: db.maintenance?.filter((e) => e.serverId !== id),
          jobs: db.jobs?.filter((j) => j.plan.serverId !== id),
          servers: db.servers.filter((s) => s.id !== id),
          events: db.events.filter((e) => e.serverId !== id),
        })
        counters.delete(id)
      },
    },
    metrics: {
      async refresh() {
        now = Date.now()
      },
      async diagnostics() {
        const active = db.servers.filter((s) => !s.offlineAt).length
        return {
          version: panelVersion + '-demo',
          agentVersion: panelVersion,
          uptime: now - started,
          databaseBytes: JSON.stringify(db).length,
          walBytes: 0,
          backupBytes: 0,
          registered: db.servers.length,
          active,
          unavailable: db.servers.length - active,
          reports: active * Math.floor((now - started) / 5000),
          errors: 0,
          lastBackup: null,
          databaseOk: true,
          backupOk: true,
          backupIntervalHours: 24,
          backupRetentionDays: 7,
          backupLimit: 7,
        }
      },
      async current() {
        const { month: start } = boundaries(now, db.settings.timezone, 1)
        return db.servers.map((s) => detailedSnapshot(s, snapshot(s, now, month(s, start))))
      },
      async history(range, id, end) {
        const list = id ? [get(id)] : db.servers.filter((s) => !s.offlineAt)
        return list.map((s) => {
          const points = history(s, range, Math.min(end ?? now, now))
          return id ? detailedSeries(s, points, range) : { id: s.id, points }
        })
      },
      async traffic(id) {
        return {
          ...report(get(id), now, db.settings.timezone),
          daily: dailyTraffic(get(id), now, db.settings.timezone),
        }
      },
      subscribe(interval, onUpdate) {
        const refresh = () => {
          if (!document.hidden) {
            now = Date.now()
            onUpdate()
          }
        }
        const timer = window.setInterval(refresh, interval * 1000)
        document.addEventListener('visibilitychange', refresh)
        refresh()
        return () => {
          clearInterval(timer)
          document.removeEventListener('visibilitychange', refresh)
        }
      },
    },
    incidents: {
      async stats() {
        return stats(db.events)
      },
      async timeline(id) {
        const event = db.events.find((e) => e.id === id)
        if (!event) return []
        const entries: TimelineEntry[] = [
          { time: event.started, kind: 'opened', detail: '' },
          ...(comments.get(id) ?? []),
        ]
        if (event.monitorId) {
          entries.push(
            { time: event.started - 180000, kind: 'lastSuccess', detail: '' },
            { time: event.started - 120000, kind: 'failure', detail: event.resource ?? '' },
            { time: event.started + 1000, kind: 'queued', detail: '' },
          )
        }
        if (event.acknowledgedAt)
          entries.push({ time: event.acknowledgedAt, kind: 'acknowledged', detail: '' })
        if (event.ended) entries.push({ time: event.ended, kind: 'resolved', detail: '' })
        return entries.sort((a, b) => a.time - b.time)
      },
      async comment(id, comment) {
        comments.set(id, [
          ...(comments.get(id) ?? []),
          { time: Date.now(), kind: 'comment', detail: comment },
        ])
      },
      async availability(id, days = 30) {
        return availability(
          db.monitoring ?? [],
          db.servers.filter((s) => !id || s.id === id),
          now,
          days,
          db.maintenance,
        )
      },
      async page(f) {
        const q = f.q?.trim().toLowerCase()
        const all = db.events.filter(
          (e) =>
            (!f.id || f.id === e.id) &&
            (!f.monitor || f.monitor === e.monitorId) &&
            (!f.source || f.source === (e.source ?? 'server')) &&
            (!f.server || f.server === e.serverId) &&
            (!f.type || f.type === e.type) &&
            (!f.status || f.status === e.status) &&
            (!f.severity || f.severity === e.severity) &&
            (f.from == null || e.started >= f.from) &&
            (f.until == null || e.started < f.until) &&
            (!q ||
              f.types?.split(',').includes(e.type) ||
              [e.serverId ? get(e.serverId).name : e.label, e.type, e.resource]
                .join(' ')
                .toLowerCase()
                .includes(q)),
        )
        return { items: all.slice((f.page - 1) * f.limit, f.page * f.limit), total: all.length }
      },
      async list() {
        return db.events
      },
      async acknowledge(id) {
        save({
          events: db.events.map((e) =>
            e.id === id && e.status === 'active'
              ? { ...e, status: 'acknowledged', acknowledgedAt: Date.now() }
              : e,
          ),
        })
      },
    },
    settings: {
      async load() {
        return db.settings
      },
      async save(settings) {
        save({ settings })
      },
    },
    auth: {
      authenticated: () => authenticated,
      async login(email, password) {
        if (!email.trim() || !password) throw new Error('Empty fields')
        authenticated = true
        try {
          sessionStorage.removeItem('engicloud:logout')
        } catch {
          /* Session only. */
        }
      },
      logout() {
        authenticated = false
        try {
          sessionStorage.setItem('engicloud:logout', '1')
        } catch {
          /* Session only. */
        }
      },
      async changePassword(password) {
        if (password.length < 8) throw new Error('Invalid password')
      },
    },
  }
}
