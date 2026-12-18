import type { Key } from '@/locales'
import type { PortRule, SetupStep, SetupProfile } from '@/services/api/setup'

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
  firewallConflict: 'Existing firewall rules need review. EngiCloud will preserve them.',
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
export function sameRule(a: PortRule, b: PortRule) {
  return a.port === b.port && a.protocol === b.protocol && a.source === b.source
}
// Canonical bit prefixes keep aliases and overlapping networks out of one
// port's allow list. The server independently validates every rule.
function network(source: string): string | undefined {
  if (source === 'any') return ''
  const [ip, mask, extra] = source.split('/')
  if (extra !== undefined) return
  let bits: string
  const v6 = ip.includes(':')
  if (v6) {
    const parts = ip.split('::')
    if (parts.length > 2) return
    const groups = parts.map((part) => (part ? part.split(':') : []))
    const size = groups.flat().length
    if ((parts.length === 1 && size !== 8) || (parts.length === 2 && size >= 8)) return
    const words = [...groups[0], ...Array<string>(8 - size).fill('0'), ...(groups[1] ?? [])]
    if (words.some((w) => !/^[a-f\d]{1,4}$/i.test(w))) return
    bits = words.map((w) => parseInt(w, 16).toString(2).padStart(16, '0')).join('')
    if (bits.startsWith('11111111') || bits.startsWith('0'.repeat(80) + '1'.repeat(16))) return
  } else {
    const bytes = ip.split('.')
    if (bytes.length !== 4 || bytes.some((b) => !/^(0|[1-9]\d{0,2})$/.test(b) || +b > 255)) return
    bits = bytes.map((b) => (+b).toString(2).padStart(8, '0')).join('')
    if (bits.startsWith('1110')) return
  }
  const n = mask === undefined ? bits.length : Number(mask)
  if (
    (mask !== undefined && !/^[1-9]\d{0,2}$/.test(mask)) ||
    n > bits.length ||
    !bits.includes('1') ||
    bits.slice(n).includes('1')
  )
    return
  return (v6 ? '6' : '4') + bits.slice(0, n)
}

export function validRules(rules: PortRule[]) {
  if (rules.length > 32) return false
  const sources: string[] = []
  return rules.every((r, i) => {
    const bits = network(r.source)
    if (
      bits === undefined ||
      !Number.isInteger(r.port) ||
      r.port < 1 ||
      r.port > 65535 ||
      (r.protocol === 'tcp' && [2375, 2376].includes(r.port))
    )
      return false
    sources.push(bits)
    return !rules
      .slice(0, i)
      .some(
        (p, j) =>
          p.port === r.port &&
          p.protocol === r.protocol &&
          (bits.startsWith(sources[j]) || sources[j].startsWith(bits)),
      )
  })
}
