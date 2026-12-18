import type { Series, Server, Settings, Snapshot, TrafficReport, Incident } from '@/types'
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

  function clear() {
    sessionStorage.removeItem(storageKey)
    key = ''
    reading = undefined
  }
  async function request<T = void>(path: string, method = 'GET', data?: unknown): Promise<T> {
    const sent = key
    const response = await fetch(api + path, {
      method,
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
    return response.status === 204 ? (undefined as T) : response.json()
  }
  function state() {
    return (reading ??= request<State>('/state').finally(() => {
      reading = undefined
    }))
  }
  return {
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
      history(range, id) {
        const params = new URLSearchParams({ range })
        if (id) params.set('id', id)
        return request<Series[]>('/history?' + params)
      },
      traffic(id) {
        return request<TrafficReport>('/traffic/' + encodeURIComponent(id))
      },
      subscribe(interval, onUpdate) {
        const url = new URL(api + '/live', location.href)
        url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:'
        let socket: WebSocket | undefined
        let last = 0
        let retryAt = 0
        function refresh() {
          if (key && !document.hidden) {
            last = Date.now()
            onUpdate()
          }
        }
        function connect() {
          if (socket || !key || document.hidden || Date.now() < retryAt) return
          const ws = new WebSocket(url)
          socket = ws
          ws.onopen = () => ws.send(key)
          ws.onmessage = () => {
            if (Date.now() - last >= interval * 1000 - 150) refresh()
          }
          ws.onclose = () => {
            socket = undefined
            retryAt = Date.now() + 15000
          }
        }
        const timer = window.setInterval(() => {
          connect()
          if (Date.now() - last >= interval * 1000 + 1000) refresh()
        }, 1000)
        document.addEventListener('visibilitychange', refresh)
        return () => {
          clearInterval(timer)
          document.removeEventListener('visibilitychange', refresh)
          if (socket) {
            socket.onmessage = null
            socket.close()
          }
        }
      },
    },
    incidents: {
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
