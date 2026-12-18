import { setupSimulation } from './setup'
import { running, type SetupJob } from '../api/setup'
import type { Services } from '../api/contracts'
import type { Incident, Server, ServerInfo, Settings, Traffic } from '@/types'
import { defaults, models, seedEvents, seedServers } from './seed'
import { history, snapshot, volume } from './simulator'
import { boundaries, report } from './periods'

interface Database {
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
  save({})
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
  function displayServer(server: Server): Server {
    const setupMaintenance = db.jobs?.some((j) => running(j) && j.plan.serverId === server.id) ?? false
    const status =
      server.maintenance || setupMaintenance
        ? 'maintenance'
        : server.offlineAt
          ? 'offline'
          : db.events.some((e) => e.serverId === server.id && e.status !== 'resolved')
            ? 'warning'
            : 'online'
    return { ...server, setupMaintenance, status }
  }
  return {
    setup: setupSimulation(
      () => db,
      (jobs) => {
        const active = new Set(jobs.filter(running).map((j) => j.plan.serverId))
        const events = db.events.map((e): Incident =>
          active.has(e.serverId) && e.status !== 'resolved'
            ? { ...e, status: 'resolved', ended: Date.now() }
            : e,
        )
        save({ jobs, events })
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
        save({ servers: db.servers.map((s) => (s.id === id ? server : s)) })
        return displayServer(server)
      },
      async remove(id) {
        get(id)
        if (db.jobs?.some((j) => j.plan.serverId === id && running(j))) throw new Error('busy')
        save({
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
      async current() {
        const { month: start } = boundaries(now, db.settings.timezone, 1)
        return db.servers.map((s) => snapshot(s, now, month(s, start)))
      },
      async history(range, id) {
        const list = id ? [get(id)] : db.servers.filter((s) => !s.offlineAt)
        return list.map((s) => ({ id: s.id, points: history(s, range, now) }))
      },
      async traffic(id) {
        return report(get(id), now, db.settings.timezone)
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
      async list() {
        return db.events
      },
      async acknowledge(id) {
        save({
          events: db.events.map((e) =>
            e.id === id && e.status === 'active' ? { ...e, status: 'acknowledged' } : e,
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
