import { siteUpdateApi } from './siteUpdate'
import { monitorApi } from './monitors'
import { maintenanceApi } from './maintenance'
import { unitApi } from './services'
import { notificationApi } from './notifications'
import { connectionStatus } from './connection'
import type {
  Series,
  Server,
  Settings,
  Snapshot,
  TrafficReport,
  Incident,
  IncidentStats,
  TimelineEntry,
  Availability,
  Diagnostics,
} from '@/types'
import type { Enrollment, Services } from './contracts'
import type { HostCheck, SetupPlan, SetupJob } from './setup'
import { defaults } from '../defaults'

interface Session {
  authenticated: boolean
  setupRequired?: boolean
  settings?: Partial<Settings>
}
interface State {
  servers: Server[]
  metrics: Snapshot[]
}
const storageKey = 'engicloud:session'
export function createApi(api: string): Services {
  let key = sessionStorage.getItem(storageKey) ?? ''
  let setup = false
  let available = true
  let reading: Promise<State> | undefined
  let successful = Date.now()
  let failed = false

  function clear() {
    sessionStorage.removeItem(storageKey)
    key = ''
    reading = undefined
  }
  async function request<T = void>(path: string, method = 'GET', data?: unknown): Promise<T> {
    const sent = key
    const response = await fetch(api + path, {
      method,
      signal: method === 'GET' ? AbortSignal.timeout(20000) : undefined,
      credentials: 'omit',
      cache: 'no-store',
      redirect: 'error',
      headers: {
        ...(sent ? { 'X-EngiCloud-Session': sent } : {}),
        ...(data ? { 'Content-Type': 'application/json' } : {}),
      },
      body: data ? JSON.stringify(data) : undefined,
    })
    if (response.status === 401 && sent && key === sent && path !== '/login') {
      clear()
      window.location.replace(import.meta.env.BASE_URL + 'login')
    }
    if (!response.ok && path.startsWith('/setup')) {
      const problem: unknown = await response.json().catch(() => null)
      if (
        problem &&
        typeof problem === 'object' &&
        'error' in problem &&
        typeof problem.error === 'string'
      ) {
        throw new Error(problem.error)
      }
      throw new Error(response.status === 404 ? 'disabled' : 'internal')
    }
    if (!response.ok) throw new Error(String(response.status))
    return response.status === 204 || response.status === 202 ? (undefined as T) : response.json()
  }
  function state() {
    return (reading ??= request<State>('/state')
      .then(
        (data) => {
          successful = Date.now()
          failed = false
          return data
        },
        (error) => {
          failed = true
          throw error
        },
      )
      .finally(() => {
        reading = undefined
      }))
  }
  return {
    siteUpdate: siteUpdateApi(request),
    monitors: monitorApi(request),
    units: unitApi(request),
    maintenance: maintenanceApi(request),
    notifications: notificationApi(request),
    setup: {
      async list(server) {
        try {
          return await request<{ available: boolean; jobs: SetupJob[] }>(
            '/setup' + (server ? '?server=' + encodeURIComponent(server) : ''),
          )
        } catch (e) {
          if (e instanceof Error && e.message === 'disabled') return { available: false, jobs: [] }
          throw e
        }
      },
      key: (target, password) => request<HostCheck>('/setup/key', 'POST', { target, password }),
      preview: (input) => request<SetupPlan>('/setup/preview', 'POST', input),
      apply: (id, approval) =>
        request<SetupJob>('/setup/' + encodeURIComponent(id) + '/apply', 'POST', approval),
      cancel: (id) => request<void>('/setup/' + encodeURIComponent(id), 'DELETE'),
    },
    servers: {
      async list() {
        return (await state()).servers
      },
      async create() {
        throw new Error('An agent must complete enrollment')
      },
      invite(info) {
        return request<Enrollment>('/enrollments', 'POST', info)
      },
      async update(id, config) {
        await request('/servers/' + encodeURIComponent(id), 'PUT', config)
        const updated = (await request<State>('/state')).servers.find((s) => s.id === id)
        if (!updated) throw new Error('Server missing')
        return updated
      },
      remove(id) {
        return request('/servers/' + encodeURIComponent(id), 'DELETE')
      },
    },
    metrics: {
      async refresh() {
        reading = undefined
      },
      async current() {
        return (await state()).metrics
      },
      diagnostics: () => request<Diagnostics>('/diagnostics'),
      history(range, id, end, resource) {
        const params = new URLSearchParams({ range })
        if (id) params.set('id', id)
        if (end) params.set('end', String(end))
        if (id && resource) params.set('resource', resource)
        return request<Series[]>('/history?' + params)
      },
      traffic(id) {
        return request<TrafficReport>('/traffic/' + encodeURIComponent(id))
      },
      subscribe(interval, onUpdate, onStatus, onChange) {
        const url = new URL(api + '/live', location.href)
        url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:'
        let socket: WebSocket | undefined
        let last = 0,
          retryAt = 0,
          attempt = 0,
          heartbeat = 0,
          ready = false
        function status() {
          onStatus?.(
            connectionStatus(navigator.onLine, ready, Date.now() - successful, interval, failed),
          )
        }
        function refresh() {
          if (key && !document.hidden) {
            last = Date.now()
            onUpdate()
          }
        }
        function disconnect() {
          if (socket) {
            socket.onmessage = socket.onopen = socket.onclose = socket.onerror = null
            socket.close()
            socket = undefined
          }
          ready = false
        }
        function retry() {
          disconnect()
          retryAt = Date.now() + Math.min(30000, 1000 * 2 ** Math.min(5, attempt++))
          status()
        }
        function connect() {
          if (socket || !key || document.hidden || !navigator.onLine || Date.now() < retryAt) return
          try {
            const ws = new WebSocket(url)
            socket = ws
            heartbeat = Date.now()
            ws.onopen = () => ws.send(key)
            ws.onmessage = ({ data }) => {
              const first = !ready
              heartbeat = Date.now()
              ready = true
              attempt = 0
              const [topic, id] = typeof data === 'string' ? data.split(':') : []
              if (data === 'refresh' && !first) onChange?.('refresh', '')
              else if (first && last > 0) onChange?.('refresh', '')
              else if (
                topic === 'monitors' ||
                topic === 'notifications' ||
                topic === 'maintenance' ||
                topic === 'incidents'
              )
                onChange?.(topic, id ?? '')
              if (first || heartbeat - last >= interval * 1000 - 150) refresh()
              status()
            }
            ws.onclose = ws.onerror = retry
          } catch {
            retry()
          }
        }
        function tick() {
          if (document.hidden) return
          if (socket && Date.now() - heartbeat > (ready ? 40000 : 12000)) retry()
          connect()
          if (Date.now() - last >= interval * 1000 + 1000) refresh()
          status()
        }
        function resume() {
          if (!navigator.onLine) disconnect()
          retryAt = 0
          last = 0
          tick()
        }
        const timer = window.setInterval(tick, 1000)
        window.addEventListener('online', resume)
        window.addEventListener('offline', resume)
        document.addEventListener('visibilitychange', resume)
        // A StrictMode mount may be discarded before its first frame.
        const start = window.setTimeout(connect, 0)
        status()
        return () => {
          clearTimeout(start)
          clearInterval(timer)
          window.removeEventListener('online', resume)
          window.removeEventListener('offline', resume)
          document.removeEventListener('visibilitychange', resume)
          disconnect()
        }
      },
    },
    incidents: {
      stats: () => request<IncidentStats>('/incidents/stats'),
      timeline: (id) => request<TimelineEntry[]>('/incidents/' + encodeURIComponent(id) + '/timeline'),
      comment: (id, comment) =>
        request('/incidents/' + encodeURIComponent(id) + '/timeline', 'POST', { comment }),
      availability: (id, days = 30) =>
        request<Availability>(
          '/availability?' + new URLSearchParams({ days: String(days), ...(id ? { id } : {}) }),
        ),
      page(filters) {
        const params = new URLSearchParams()
        for (const [key, value] of Object.entries(filters))
          if (value !== undefined && value !== '') params.set(key, String(value))
        return request<{ items: Incident[]; total: number }>('/incidents?' + params)
      },
      list: () => request<Incident[]>('/events'),
      acknowledge: (id) => request('/events/' + encodeURIComponent(id), 'PUT'),
    },
    settings: {
      async load() {
        try {
          const data = await request<Session>('/session')
          if (!data.authenticated) clear()
          setup = !!data.setupRequired
          available = true
          return { ...defaults, ...data.settings }
        } catch {
          available = false
          key = ''
          return defaults
        }
      },
      save: (prefs: Settings) => request('/settings', 'PUT', prefs),
    },
    auth: {
      authenticated: () => !!key,
      setupRequired: () => setup,
      available: () => available,
      async login(email, password, code) {
        const { session } = await request<{ session: string }>('/login', 'POST', {
          email,
          password,
          code,
        })
        sessionStorage.setItem(storageKey, session)
        key = session
        setup = false
      },
      async logout() {
        try {
          await request('/logout', 'POST')
        } finally {
          clear()
          window.location.replace(import.meta.env.BASE_URL + 'login')
        }
      },
      changePassword: (password, currentPassword) =>
        request('/password', 'PUT', { password, currentPassword }),
    },
  }
}
