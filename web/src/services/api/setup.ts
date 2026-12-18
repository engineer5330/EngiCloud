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
    examples?: { ip: string; release: string; rollback?: boolean }[]
  }>
  key(target: SshTarget, password: string): Promise<HostCheck>
  preview(input: PreviewRequest): Promise<SetupPlan>
  apply(id: string): Promise<SetupJob>
  cancel(id: string): Promise<void>
}

export function running(job: SetupJob) {
  return job.status === 'running' || job.status === 'restoring'
}
