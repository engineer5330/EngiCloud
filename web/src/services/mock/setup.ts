import type { Server } from '@/types'
import {
  running,
  type SetupService,
  type HostFacts,
  type SetupPlan,
  type SshTarget,
  type SetupJob,
  type SetupInfo,
  type SetupStep,
} from '../api/setup'

// The offline demonstration never opens a connection or retains authentication data.
export function setupSimulation(
  read: () => { jobs?: SetupJob[]; servers: Server[] },
  save: (jobs: SetupJob[]) => void,
  create: (info: SetupInfo, target: SshTarget, release: string) => Server,
): SetupService {
  let sequence = 0
  const next = () => 'demo-' + Date.now() + '-' + ++sequence
  const pending = new Map<string, SetupPlan>()
  const checks = new Map<string, { target: SshTarget; expires: number }>()
  const jobs = () => read().jobs ?? []
  function examples() {
    const used = new Set([
      ...read().servers.map((s) => s.ip),
      ...jobs()
        .filter(running)
        .map((j) => j.plan.target.ip),
    ])
    const free = (base: string) =>
      Array.from({ length: 254 }, (_, i) => base + (((100 + i) % 254) + 1)).find((ip) => !used.has(ip))
    const noble = free('192.0.2.')
    const jammy = free('198.51.100.')
    return [
      ...(noble ? [{ ip: noble, release: '24.04' }] : []),
      ...(jammy ? [{ ip: jammy, release: '22.04' }] : []),
      { ip: '203.0.113.111', release: '24.04', rollback: true },
    ]
  }
  const fingerprint = 'SHA256:DEMO-K8dlVIr6vRCxVqIfL6u4GTl61y9sqq24Bx03X'
  function progress(job: SetupJob): SetupJob {
    if (!running(job)) return job
    const { profile, facts, steps, target, info } = job.plan
    const index = Math.max(0, Math.floor((Date.now() - job.started) / 600))
    const restore = target.ip === '203.0.113.111' && profile.firewall
    const failedAt = steps.indexOf('verify')
    if (restore && index >= failedAt) {
      const restoring = index < failedAt + 3
      return {
        ...job,
        status: restoring ? 'restoring' : 'failed',
        completed: steps.slice(0, failedAt),
        current: 'verify',
        problem: restoring ? 'access' : 'restored',
        cause: 'access',
        updated: Date.now(),
        restoreBy: restoring ? job.started + (failedAt + 3) * 600 : null,
      }
    }
    if (index < steps.length - 1)
      return { ...job, completed: steps.slice(0, index), current: steps[index], updated: Date.now() }
    // Registration precedes the final monitoring check, as in Core.
    const serverId = job.plan.serverId ?? create(info, target, facts.release).id
    if (index < steps.length)
      return {
        ...job,
        plan: { ...job.plan, serverId },
        completed: steps.slice(0, index),
        current: 'finish',
        updated: Date.now(),
      }
    const result = {
      ...facts,
      agent: true,
      passwordDisabled: facts.passwordDisabled || profile.disablePassword,
      rootDisabled: facts.rootDisabled || profile.disableRoot,
      updatesEnabled: facts.updatesEnabled || profile.updates,
      ufw: facts.ufw || profile.firewall,
      rules: profile.firewall ? profile.rules : facts.rules,
      docker: profile.docker ? facts.docker || '29.0' : facts.docker,
      compose: profile.docker ? facts.compose || '2.40' : facts.compose,
    }
    result.dockerGuard = !!result.docker && result.ufw
    return {
      ...job,
      plan: { ...job.plan, serverId },
      completed: steps,
      current: 'finish',
      updated: Date.now(),
      status: 'done',
      result,
    }
  }
  return {
    async list(server) {
      if (jobs().some(running)) save(jobs().map(progress))
      return {
        available: true,
        jobs: jobs().filter((j) => !server || j.plan.serverId === server),
        examples: examples(),
      }
    },
    async key(target) {
      for (const [id, v] of checks) if (v.expires < Date.now()) checks.delete(id)
      for (const [id, v] of pending) if (v.expiresAt < Date.now()) pending.delete(id)
      const id = next(),
        expiresAt = Date.now() + 180000
      checks.set(id, { target, expires: expiresAt })
      return {
        id,
        fingerprint,
        previous: jobs().some((j) => j.plan.target.ip === target.ip) ? fingerprint : null,
        expiresAt,
      }
    },
    async preview({ id, fingerprint: pin, info, profile, serverId }) {
      const check = checks.get(id)
      checks.delete(id)
      if (!check || check.expires <= Date.now()) throw new Error('expired')
      if (pin !== fingerprint) throw new Error('hostChanged')
      const { target } = check,
        server = read().servers.find((s) => s.id === serverId)
      if (server && !/^Ubuntu (22|24)\.04/.test(server.os)) throw new Error('unsupported')
      if (server?.offlineAt) throw new Error('unreachable')
      if (!info && !server) throw new Error('agentConflict')
      const meta = info ?? server!
      const old = serverId
        ? jobs().find((j) => j.plan.serverId === serverId && j.status === 'done')?.result
        : null
      const facts: HostFacts = old ?? {
        release: server?.os.includes('22.04') || target.ip.startsWith('198.51.100.') ? '22.04' : '24.04',
        arch: 'amd64',
        sshPort: target.port,
        sshConflict: false,
        passwordDisabled: false,
        rootDisabled: false,
        updatesEnabled: true,
        updateConflict: false,
        listeners: [{ port: target.port, protocol: 'tcp' }],
        reboot: false,
        ufw: false,
        rules: [],
        docker: '',
        compose: '',
        published: [],
        dockerGuard: false,
        firewallConflict: false,
        networkConflict: false,
        packageConflict: false,
        agent: !!server,
      }
      const issues: string[] = []
      if (!server && read().servers.some((s) => s.ip === target.ip)) issues.push('agentConflict')
      if (
        profile.firewall &&
        profile.rules.some((r) => r.protocol === 'tcp' && r.port === facts.sshPort)
      )
        issues.push('portConflict')
      const steps: SetupStep[] = ['check']
      if (profile.updates) steps.push('updates')
      if (profile.docker && !facts.docker) steps.push('docker')
      if (profile.firewall) steps.push('firewall')
      const harden = profile.disablePassword || profile.disableRoot
      if (harden) steps.push('hardening')
      if (harden || profile.firewall) steps.push('verify')
      if (!server) steps.push('agent')
      steps.push('finish')
      const plan: SetupPlan = {
        id: next(),
        name: meta.name,
        serverId: serverId ?? null,
        info: {
          name: meta.name,
          country: meta.country,
          city: meta.city,
          provider: meta.provider,
          tags: meta.tags,
          description: meta.description,
        },
        target,
        profile,
        fingerprint,
        steps,
        facts,
        issues,
        expiresAt: Date.now() + 180000,
      }
      if (!issues.length) pending.set(plan.id, plan)
      return plan
    },
    async apply(id) {
      const plan = pending.get(id)
      pending.delete(id)
      if (!plan || plan.expiresAt <= Date.now()) throw new Error('expired')
      if (
        jobs().some(
          (j) => running(j) && (j.plan.name === plan.name || j.plan.target.ip === plan.target.ip),
        )
      )
        throw new Error('busy')
      const job: SetupJob = {
        plan,
        completed: [],
        current: 'check',
        status: 'running',
        problem: null,
        started: Date.now(),
        updated: Date.now(),
        restoreBy: null,
        result: null,
      }
      save([job, ...jobs()].slice(0, 50))
      return job
    },
    async cancel(id) {
      checks.delete(id)
      pending.delete(id)
    },
  }
}
