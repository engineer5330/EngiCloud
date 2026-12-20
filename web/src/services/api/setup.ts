import type { ServerInfo } from '@/types'

export interface SshTarget {
  ip: string
  port: number
  user: string
}

export interface PortRule {
  port: number
  protocol: 'tcp' | 'udp'
  source: string
}

export interface SetupProfile {
  updates: boolean
  docker: boolean
  firewall: boolean
  rules: PortRule[]
  disablePassword: boolean
  disableRoot: boolean
}

export interface SetupTemplate {
  name: string
  profile: SetupProfile
}

export type SetupInfo = Omit<ServerInfo, 'os' | 'arch'>

export interface HostCheck {
  id: string
  fingerprint: string
  previous: string | null
  expiresAt: number
}

export interface PreviewRequest {
  id: string
  fingerprint: string
  replaceKey: boolean
  access: { method: 'password' | 'key'; secret: string; sudoPassword: string }
  serverId?: string
  info?: SetupInfo
  profile: SetupProfile
}

export type FirewallMode = 'preserve' | 'merge' | 'replace'

export type FirewallReason =
  | 'existingUfw'
  | 'inactiveRules'
  | 'policyChanged'
  | 'defaultsChanged'
  | 'sshChanged'
  | 'sshRestricted'
  | 'hookChanged'
  | 'kernelChanged'
  | 'firewalld'
  | 'nftables'
  | 'nftTables'
  | 'ipv6Off'
  | 'inputChain'
  | 'customUfw'
  | 'incomplete'
  | 'invalidPolicy'
  | 'unreadable'
  | 'dockerPublished'
  | 'dockerNetwork'

export interface FirewallEntry {
  family: 4 | 6
  action: 'allow' | 'deny' | 'reject' | 'limit' | 'other'
  protocol: PortRule['protocol'] | 'any' | 'other'
  ports: string
  source: string
  destination: string
  direction: 'in' | 'out' | 'route'
  scoped: boolean
  kernel: boolean
}
export interface FirewallAudit {
  entries: FirewallEntry[]
  reasons: FirewallReason[]
  inherited: boolean
}

export interface FirewallChoice {
  mode: FirewallMode
  conflicts: number[]
  rules: PortRule[]
  issues: string[]
  steps: SetupStep[]
}

export interface FirewallApproval {
  mode: FirewallMode
  confirmReplace: boolean
}

export interface HostFacts {
  release: string
  arch: string
  sshPort: number
  sshConflict: boolean
  passwordDisabled: boolean
  rootDisabled: boolean
  updatesEnabled: boolean
  updateConflict: boolean
  listeners: Pick<PortRule, 'port' | 'protocol'>[]
  reboot: boolean
  ufw: boolean
  rules: PortRule[]
  docker: string
  compose: string
  published: number[]
  dockerGuard: boolean
  firewallConflict: boolean
  firewallAudit?: FirewallAudit
  packageConflict: boolean
  networkConflict: boolean
  agent: boolean
}

export type SetupStep =
  'check' | 'updates' | 'docker' | 'firewall' | 'hardening' | 'verify' | 'agent' | 'finish'

export interface SetupPlan {
  id: string
  name: string
  target: SshTarget
  fingerprint: string
  serverId: string | null
  info: SetupInfo
  profile: SetupProfile
  firewallMode?: FirewallMode
  choices?: FirewallChoice[]
  facts: HostFacts
  issues: string[]
  steps: SetupStep[]
  expiresAt: number
}

export interface SetupJob {
  plan: SetupPlan
  status: 'running' | 'restoring' | 'done' | 'failed'
  current: SetupStep
  completed: SetupStep[]
  durations?: Partial<Record<SetupStep, number>>
  rebootRequired?: boolean
  problem: string | null
  cause?: string
  started: number
  updated: number
  restoreBy: number | null
  result: HostFacts | null
}

export interface SetupService {
  list(server?: string): Promise<{
    available: boolean
    jobs: SetupJob[]
    examples?: {
      ip: string
      release: string
      rollback?: boolean
      unconfirmed?: boolean
      existingUfw?: boolean
    }[]
  }>
  key(target: SshTarget, password: string): Promise<HostCheck>
  preview(input: PreviewRequest): Promise<SetupPlan>
  apply(id: string, approval?: FirewallApproval): Promise<SetupJob>
  cancel(id: string): Promise<void>
}

export function running(job: SetupJob) {
  return job.status === 'running' || job.status === 'restoring'
}
