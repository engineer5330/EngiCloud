import type { Key } from '@/locales'
import type { FirewallMode, SetupStep, SetupProfile } from '@/services/api/setup'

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
