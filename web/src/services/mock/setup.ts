import type { Server } from '@/types'
import {
  running,
  type SetupService,
  type HostFacts,
  type SetupPlan,
  type SshTarget,
  type SetupJob,
  type SetupInfo,
} from '../api/setup'
import { choices, externalUfw, simulatedAudit } from './firewall'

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
      ...(!used.has('203.0.113.112')
        ? [{ ip: '203.0.113.112', release: '24.04', existingUfw: true }]
        : []),
      { ip: '203.0.113.111', release: '24.04', rollback: true },
      { ip: '203.0.113.113', release: '24.04', unconfirmed: true },
    ]
  }
  const fingerprint = 'SHA256:DEMO-K8dlVIr6vRCxVqIfL6u4GTl61y9sqq24Bx03X'
  function progress(job: SetupJob): SetupJob {
    if (!running(job)) return job
    const { profile, facts, steps, target, info } = job.plan
    const stepMs = 600
    const index = Math.max(0, Math.floor((Date.now() - job.started) / stepMs))
    const unconfirmed = target.ip === '203.0.113.113'
    const failedAt = steps.indexOf('verify')
    const restore = (target.ip === '203.0.113.111' || unconfirmed) && failedAt >= 0
    const completed = steps.slice(0, restore ? Math.min(index, failedAt) : index)
    const durations: SetupJob['durations'] = Object.fromEntries(completed.map((step) => [step, stepMs]))
    const rebootRequired = facts.reboot || completed.includes('updates')
    const progress = { ...job, completed, durations, rebootRequired, updated: Date.now() }
    if (restore && index >= failedAt) {
      const restoring = index < failedAt + 3
      const deadline = job.started + (failedAt + 3) * stepMs
      if (!restoring) durations.verify = stepMs
      return {
        ...progress,
        status: restoring ? 'restoring' : 'failed',
        current: 'verify',
        problem: restoring ? 'access' : unconfirmed ? 'unknown' : 'restored',
        cause: 'access',
        updated: Math.min(Date.now(), deadline),
        restoreBy: restoring ? deadline : null,
      }
    }
    if (index < steps.length - 1) return { ...progress, current: steps[index] }
    // Registration precedes the final monitoring check, as in Core.
    const serverId = job.plan.serverId ?? create(info, target, facts.release).id
    if (index < steps.length)
      return {
        ...progress,
        plan: { ...job.plan, serverId },
        current: 'finish',
      }
    const result = {
      ...facts,
      reboot: rebootRequired,
      agent: true,
      passwordDisabled: facts.passwordDisabled || profile.disablePassword,
      rootDisabled: facts.rootDisabled || profile.disableRoot,
      updatesEnabled: facts.updatesEnabled || profile.updates,
      ufw: facts.ufw || profile.firewall,
      rules: profile.firewall ? profile.rules : facts.rules,
      firewallConflict: !profile.firewall && facts.firewallConflict,
      firewallAudit: profile.firewall
        ? simulatedAudit(facts, profile.rules, job.plan.firewallMode)
        : facts.firewallAudit,
      docker: profile.docker ? facts.docker || '29.0' : facts.docker,
      compose: profile.docker ? facts.compose || '2.40' : facts.compose,
    }
    result.dockerGuard = profile.firewall ? !!result.docker && result.ufw : facts.dockerGuard
    return {
      ...progress,
      plan: { ...job.plan, serverId },
      current: 'finish',
      updated: job.started + steps.length * stepMs,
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
      const foreign = target.ip === '203.0.113.112'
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
        ufw: foreign,
        rules: [],
        docker: foreign ? '29.0' : '',
        compose: foreign ? '2.40' : '',
        published: [],
        dockerGuard: false,
        firewallConflict: foreign,
        firewallAudit: {
          entries: foreign ? externalUfw(target.port) : [],
          reasons: foreign ? ['existingUfw'] : [],
          inherited: false,
        },
        networkConflict: false,
        packageConflict: false,
        agent: !!server,
      }
      const issues: string[] = []
      if (!server && read().servers.some((s) => s.ip === target.ip)) issues.push('agentConflict')
      const options = choices(facts, profile, issues, !!server)
      const selection =
        options.find((c) => c.mode === (facts.firewallConflict ? 'preserve' : 'merge')) ?? options[0]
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
        profile: { ...profile, firewall: selection.mode !== 'preserve', rules: selection.rules },
        firewallMode: selection.mode,
        choices: options,
        fingerprint,
        steps: selection.steps,
        facts,
        issues: selection.issues,
        expiresAt: Date.now() + 180000,
      }
      if (options.some((c) => !c.issues.length)) pending.set(plan.id, structuredClone(plan))
      return plan
    },
    async apply(id, approval) {
      const plan = pending.get(id)
      pending.delete(id)
      if (!plan || plan.expiresAt <= Date.now()) throw new Error('expired')
      const choice = plan.choices?.find((c) => c.mode === (approval?.mode ?? plan.firewallMode))
      if (
        !choice ||
        (!approval && plan.facts.firewallConflict && (plan.choices?.length ?? 0) > 1) ||
        (choice.mode === 'replace') !== !!approval?.confirmReplace
      )
        throw new Error('invalid')
      if (choice.issues.length) throw new Error(choice.issues[0])
      plan.profile = { ...plan.profile, firewall: choice.mode !== 'preserve', rules: choice.rules }
      plan.steps = choice.steps
      plan.issues = []
      plan.firewallMode = choice.mode
      delete plan.choices
      if (
        jobs().some(
          (j) => running(j) && (j.plan.name === plan.name || j.plan.target.ip === plan.target.ip),
        )
      )
        throw new Error('busy')
      const job: SetupJob = {
        plan,
        completed: [],
        durations: {},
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
