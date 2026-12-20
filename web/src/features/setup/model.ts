import type { Key, Translate } from '@/locales'
import type { FirewallMode, SetupStep, SetupProfile, SetupJob } from '@/services/api/setup'

export const modeLabels: Record<FirewallMode, Key> = {
  preserve: 'Preserve',
  merge: 'Merge',
  replace: 'Replace',
}

export const stepNames: Record<SetupStep, Key> = {
  check: 'Recheck server and SSH access',
  updates: 'Install Ubuntu security updates',
  docker: 'Install Docker Engine and Compose',
  firewall: 'Apply inbound rules with rollback',
  hardening: 'Restrict SSH sign-in',
  verify: 'Verify a new SSH connection',
  agent: 'Connect EngiCloud Agent',
  finish: 'Verify the result and monitoring',
}
const errors: Record<string, Key> = {
  disabled: 'The SSH worker is unavailable. Monitoring is still available.',
  invalid: 'Check the IP address, user, ports and source networks.',
  busy: 'Another operation is in progress. Try again shortly.',
  owner: 'Check your dashboard password.',
  expired: 'The check expired. Verify the host again.',
  unreachable: 'Could not connect. Check the SSH port and provider firewall.',
  hostChanged: 'The SSH host key changed. Stop and verify it with your provider.',
  login: 'SSH sign-in failed. Check the user and sign-in method.',
  keyFormat: 'Use a dedicated unencrypted Ed25519 or RSA key.',
  privileges: 'Administrator access is required. Check sudo and Python 3.',
  unsupported: 'Requires Ubuntu Server 22.04 or 24.04 LTS, systemd and Python 3.',
  noSpace: 'Insufficient free space on the server.',
  sshConflict: 'Custom SSH settings detected. Skip SSH restrictions or review the server configuration.',
  updateConflict:
    'Custom automatic update settings detected. Skip updates or review the Ubuntu repositories.',
  packageConflict: 'Existing packages or Docker settings conflict. Skip Docker or resolve them first.',
  portConflict: 'SSH is already protected. Remove its port from the additional rules.',
  networkConflict: 'Existing Docker networking needs review. Firewall changes are blocked.',
  firewallConflict:
    'This configuration cannot be changed safely. Choose Preserve or review the firewall on the server.',
  mergeConflict:
    'A requested rule overlaps a restriction or changes an existing source. Edit the rule or preserve the current policy.',
  mergeLimit: 'Merging would exceed the rule limit. Reduce the number of rules or choose Preserve.',
  agentConflict: 'The agent does not match this server. Check its installation and server record.',
  nameConflict: 'A server with this name already exists.',
  changed: 'The server changed after inspection. Review a new plan.',
  timeout: 'The operation timed out. Recheck the server before retrying.',
  interrupted: 'Setup was interrupted. Recheck the server before continuing.',
  packages: 'Package update failed. Check the Ubuntu repositories and APT status.',
  docker: 'Docker installation or verification failed. Check the official repository.',
  firewall: 'Could not verify the firewall policy.',
  access: 'Could not verify administrator access.',
  restored: 'Previous access rules restored. Installed packages remain on the server.',
  unknown: 'Access could not be confirmed. Check the provider console before retrying.',
  agent: 'Agent verification failed. Check the service and outbound HTTPS.',
  internal: 'Could not complete the request. Check setup history before retrying.',
}
export function problem(code: unknown): Key {
  const key = code instanceof Error ? code.message : String(code)
  return Object.hasOwn(errors, key) ? errors[key] : errors.internal
}

export const standard: SetupProfile = {
  updates: true,
  docker: true,
  firewall: true,
  rules: [],
  disablePassword: false,
  disableRoot: false,
}
export function cleanProfile(profile: SetupProfile): SetupProfile {
  return {
    ...profile,
    rules: profile.firewall
      ? profile.rules.map((r) => ({ ...r, source: r.source.trim() || 'any' }))
      : [],
  }
}
export { sameRule, validRules } from '@/services/api/rules'

// Only user-editable inputs may seed a fresh inspection. Never carry an old
// fingerprint, plan ID, access confirmation or replacement approval forward.
export function setupDefaults(job?: SetupJob) {
  if (!job) return undefined
  const { target, profile, serverId, info } = job.plan
  return {
    target,
    serverId,
    info,
    profile: { ...profile, disablePassword: false, disableRoot: false },
    rules: job.result?.rules,
    failed: job.status === 'failed',
    unconfirmed: job.problem === 'unknown',
  }
}
export type SetupDefaults = ReturnType<typeof setupDefaults>

export const stepAdvice: Record<SetupStep, Key> = {
  check:
    'Compare the host fingerprint in the provider console, confirm SSH and sudo access, then request a new plan.',
  updates:
    'Check disk space, Ubuntu mirrors and the APT log. Wait for pending package operations to finish. Leave lock files in place.',
  docker:
    'Check the Docker repository, the Docker service log and the Compose plugin. Keep existing containers and data.',
  firewall: 'Check UFW rules for both IPv4 and IPv6, the SSH port and any Docker forwarding rules.',
  hardening:
    'Validate the OpenSSH configuration in the provider console and verify key access for a separate administrator.',
  verify:
    'Check a second SSH login, the host fingerprint and sudo privileges before closing the original session.',
  agent:
    'Check the engicloud-agent service and outbound HTTPS. Keep any existing server record and its key.',
  finish:
    'Check the final configuration and recent reports from this agent in Core. Keep the server record and its history.',
}

export function stepElapsed(job: SetupJob, step: SetupStep, now: number) {
  const measured = job.durations?.[step]
  if (measured != null) return measured
  if (job.status !== 'running' || job.current !== step || !job.durations) return
  let elapsed = now - job.started
  for (const previous of job.completed) {
    const ms = job.durations[previous]
    if (ms == null) return
    elapsed -= ms
  }
  return Math.max(0, elapsed)
}

export function elapsedText(ms: number, t: Translate) {
  if (ms < 1000) return ms + ' ' + t('ms')
  const seconds = Math.floor(ms / 1000)
  const hours = Math.floor(seconds / 3600)
  const minutes = Math.floor(seconds / 60) % 60
  return [hours ? hours + t('h') : '', minutes || hours ? minutes + t('m') : '', (seconds % 60) + t('s')]
    .filter(Boolean)
    .join(' ')
}
