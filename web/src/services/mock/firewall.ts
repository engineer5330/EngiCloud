import type {
  FirewallChoice,
  FirewallEntry,
  FirewallMode,
  HostFacts,
  PortRule,
  SetupProfile,
  SetupStep,
} from '../api/setup'
import { network, sameRule, validRules } from '../api/rules'

function entry(rule: PortRule, family: 4 | 6, action: FirewallEntry['action'] = 'allow'): FirewallEntry {
  return {
    family,
    action,
    ports: String(rule.port),
    protocol: rule.protocol,
    source: rule.source,
    direction: 'in',
    destination: 'any',
    scoped: false,
    kernel: false,
  }
}

function entries(rules: PortRule[]) {
  return rules.flatMap((rule) =>
    rule.source === 'any'
      ? [entry(rule, 4), entry(rule, 6)]
      : [entry(rule, rule.source.includes(':') ? 6 : 4)],
  )
}

export function externalUfw(sshPort: number) {
  return [
    ...entries([
      { port: sshPort, protocol: 'tcp', source: 'any' },
      { port: 80, protocol: 'tcp', source: 'any' },
    ]),
    entry({ port: 5432, protocol: 'tcp', source: '192.0.2.0/24' }, 4),
    entry({ port: 8080, protocol: 'tcp', source: 'any' }, 4, 'deny'),
    entry({ port: 8080, protocol: 'tcp', source: 'any' }, 6, 'deny'),
  ]
}
function overlap(e: FirewallEntry, r: PortRule) {
  if (e.direction !== 'in' || e.ports !== String(r.port) || e.protocol !== r.protocol) return false
  if (r.source !== 'any' && r.source.includes(':') !== (e.family === 6)) return false
  const a = network(e.source) ?? '',
    b = network(r.source) ?? ''
  return (a.startsWith(b) || b.startsWith(a)) && (e.action !== 'allow' || a !== b)
}
export function choices(
  facts: HostFacts,
  profile: SetupProfile,
  common: string[],
  existing: boolean,
): FirewallChoice[] {
  const modes: FirewallMode[] = profile.firewall ? ['preserve', 'merge', 'replace'] : ['preserve']
  return modes.map((mode) => {
    const issues = [...common],
      rules = mode === 'preserve' ? [] : [...profile.rules]
    const conflicts: number[] = []
    if (mode === 'merge') {
      for (const r of facts.rules) if (!rules.some((p) => sameRule(r, p))) rules.push(r)
      facts.firewallAudit?.entries.forEach((e, i) => {
        if (rules.some((r) => overlap(e, r))) conflicts.push(i)
      })
      if (rules.length > 32) issues.push('mergeLimit')
      else if (!validRules(rules) || conflicts.length) issues.push('mergeConflict')
    }
    if (rules.some((r) => r.protocol === 'tcp' && r.port === facts.sshPort)) issues.push('portConflict')
    if (mode === 'preserve' && profile.docker && !facts.docker && (facts.ufw || facts.firewallConflict))
      issues.push('networkConflict')
    const steps: SetupStep[] = ['check']
    if (profile.updates) steps.push('updates')
    if (profile.docker && !facts.docker) steps.push('docker')
    if (mode !== 'preserve') steps.push('firewall')
    const harden = profile.disablePassword || profile.disableRoot
    if (harden) steps.push('hardening')
    if (harden || mode !== 'preserve') steps.push('verify')
    if (!existing) steps.push('agent')
    steps.push('finish')
    return { mode, rules, issues, steps, conflicts }
  })
}

export function simulatedAudit(facts: HostFacts, rules: PortRule[], mode?: FirewallMode) {
  const inherited = mode === 'merge' && !!(facts.firewallConflict || facts.firewallAudit?.inherited)
  const previous = inherited ? (facts.firewallAudit?.entries ?? []) : []
  const next = entries([
    ...(inherited ? [] : [{ port: facts.sshPort, protocol: 'tcp' as const, source: 'any' }]),
    ...rules,
  ])
  const added = next.filter(
    (e) =>
      !previous.some(
        (p) =>
          p.ports === e.ports &&
          p.family === e.family &&
          p.source === e.source &&
          p.protocol === e.protocol,
      ),
  )
  return { entries: [...previous, ...added], reasons: [], inherited }
}
