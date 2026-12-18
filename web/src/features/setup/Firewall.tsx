import { useState } from 'react'
import { ChevronDown, Shield, ShieldAlert } from 'lucide-react'
import { useT, type Key } from '@/locales'
import { useSetting } from '@/stores/preferences'
import type {
  FirewallChoice,
  FirewallEntry,
  FirewallMode,
  FirewallReason,
  HostFacts,
  SetupPlan,
} from '@/services/api/setup'
import { masked } from '@/utils/metrics'
import { Button } from '@/components/ui/button'

import { modeLabels } from './model'

const hints: Record<FirewallMode, Key> = {
  preserve: 'Keep the current firewall and skip the rules from this profile.',
  merge: 'Keep existing rules and add compatible permissions. SSH restrictions stay in place.',
  replace:
    'Replace all UFW user rules with SSH and the ports in this plan. This includes outbound and routed rules.',
}

const reasons: Record<FirewallReason, Key> = {
  existingUfw: 'UFW is already active and is managed outside EngiCloud.',
  inactiveRules: 'UFW is off, but saved rules will take effect when it starts.',
  policyChanged: 'UFW settings have changed since the last setup.',
  defaultsChanged: 'The default UFW policies differ from this profile. Merging is unavailable.',
  sshRestricted: 'Saved rules may block this SSH connection when UFW starts. Merging is unavailable.',
  sshChanged: 'The current SSH port differs from the saved port.',
  hookChanged: 'The Docker firewall hook is missing or has changed.',
  kernelChanged: 'Active kernel rules do not match the saved policy.',
  firewalld: 'The firewalld service is active.',
  nftables: 'The nftables service is active.',
  nftTables: 'Additional nftables tables were detected.',
  ipv6Off: 'IPv6 filtering is disabled in UFW.',
  inputChain: 'The INPUT chain has rules outside UFW or a custom default policy.',
  customUfw: 'Custom UFW files or unsupported rules prevent automatic changes.',
  incomplete: 'Only part of the rule list could be read. Automatic changes are blocked.',
  invalidPolicy: 'The saved EngiCloud firewall policy cannot be read.',
  unreadable: 'The active IPv4 or IPv6 rules could not be verified.',
  dockerPublished: 'Docker already publishes ports outside EngiCloud control.',
  dockerNetwork: 'The Docker network configuration is unsupported.',
}
const actions: Record<FirewallEntry['action'], Key> = {
  allow: 'Allow',
  deny: 'Deny',
  reject: 'Reject',
  limit: 'Limit',
  other: 'Other',
}
const directions: Record<FirewallEntry['direction'], Key> = {
  in: 'Incoming',
  out: 'Outgoing',
  route: 'Forwarded',
}

function Entry({ entry, conflict }: { entry: FirewallEntry; conflict: boolean }) {
  const t = useT(),
    privacy = useSetting('privacy')
  const { protocol, ports, source, destination, direction, action, family, scoped, kernel } = entry
  const from = source === 'any' ? t('Any IP') : masked(source, privacy)
  const to = destination === 'any' ? t('Any IP') : masked(destination, privacy)
  const route = direction === 'in' && destination === 'any' ? from : from + ' → ' + to
  const service = [
    ports === 'any' ? t('Any port') : ports,
    protocol === 'any' ? '' : protocol === 'other' ? t('Other') : protocol.toUpperCase(),
  ]
    .filter(Boolean)
    .join('/')
  return (
    <li data-conflict={conflict || undefined}>
      <div className="firewall-service">
        <span className="mono">{service}</span>
        <span className="muted">
          {t(directions[direction])} · IPv{family}
        </span>
      </div>
      <span className="mono">
        {route}
        {conflict && <small className="danger">{t('Conflicts with the profile')}</small>}
        {scoped && (
          <small className="muted">
            {kernel ? 'INPUT · ' : ''}
            {t('Additional conditions')}
          </small>
        )}
      </span>
      <span className={action === 'allow' ? 'success' : action === 'limit' ? 'warning' : 'danger'}>
        {t(actions[action])}
      </span>
    </li>
  )
}

export function DetectedRules({
  facts,
  showEmpty = false,
  conflicts = [],
}: {
  facts: HostFacts
  showEmpty?: boolean
  conflicts?: number[]
}) {
  const t = useT()
  const [expanded, expand] = useState(false)
  const audit = facts.firewallAudit
  if (!audit)
    return facts.firewallConflict ? (
      <p className="warning">{t('Repeat the SSH check to see the cause and rules.')}</p>
    ) : showEmpty ? (
      <p className="muted text-xs">{t('No UFW user rules found.')}</p>
    ) : null
  const { entries, reasons: codes } = audit
  if (!showEmpty && !entries.length && !codes.length) return null
  const marked = new Set(conflicts)
  const rows = entries.map((entry, i) => ({ entry, i, conflict: marked.has(i) }))
  const shown = expanded ? rows : rows.filter((row) => row.i < 4 || row.conflict)
  const collapsible = entries.some((_, i) => i >= 4 && !marked.has(i))
  const partial = codes.some((c) =>
    [
      'unreadable',
      'incomplete',
      'customUfw',
      'firewalld',
      'nftables',
      'nftTables',
      'inputChain',
      'kernelChanged',
    ].includes(c),
  )
  return (
    <div className="firewall-detected">
      {codes.length > 0 && (
        <div className="firewall-reasons">
          <ShieldAlert size={16} aria-hidden />
          <div>
            <h3>{t('Why the firewall needs review')}</h3>
            {codes.map((c) => (
              <p key={c}>{t(reasons[c])}</p>
            ))}
          </div>
        </div>
      )}
      <div className="title-row wrap">
        <h3>
          {t('Detected rules')} <span className="muted">· {entries.length}</span>
        </h3>
        <span className="muted text-xs">{facts.ufw ? t('UFW is active') : t('UFW is inactive.')}</span>
      </div>
      {partial && (
        <p className="text-xs muted">{t('The list shows recognized UFW and INPUT rules only.')}</p>
      )}
      {shown.length > 0 ? (
        <>
          <ul className="firewall-entries" aria-label={t('Detected rules')}>
            {shown.map(({ entry, i, conflict }) => (
              <Entry key={i} entry={entry} conflict={conflict} />
            ))}
          </ul>
          {collapsible && (
            <Button
              variant="ghost"
              size="sm"
              className="self-start"
              aria-expanded={expanded}
              onClick={() => expand(!expanded)}
            >
              <ChevronDown className={expanded ? 'rotate-180' : ''} />
              {t(expanded ? 'Show less' : 'Show all')} {!expanded && '· ' + entries.length}
            </Button>
          )}
        </>
      ) : (
        !partial && <p className="muted text-xs">{t('No UFW user rules found.')}</p>
      )}
    </div>
  )
}

export function FirewallReview({
  plan,
  selectChoice,
}: {
  plan: SetupPlan
  selectChoice: (choice: FirewallChoice) => void
}) {
  const t = useT()
  const { choices, firewallMode: mode, facts } = plan
  const canChoose = choices && choices.length > 1 && mode
  const preserved = mode === 'preserve'
  const conflicts = choices?.find((c) => c.mode === mode)?.conflicts
  const retaining =
    mode === 'merge' &&
    plan.profile.rules.length >
      (choices?.find((c) => c.mode === 'replace')?.rules.length ?? plan.profile.rules.length)
  return (
    <div className="firewall-review">
      {canChoose && (
        <fieldset>
          <legend>
            <Shield size={15} aria-hidden />
            {t('Firewall rules')}
          </legend>
          <div className="firewall-choices">
            {choices.map((choice) => (
              <label key={choice.mode}>
                <input
                  type="radio"
                  name="firewallMode"
                  value={choice.mode}
                  checked={mode === choice.mode}
                  onChange={() => selectChoice(choice)}
                />
                <span>{t(modeLabels[choice.mode])}</span>
              </label>
            ))}
          </div>
          <p aria-live="polite" className={mode === 'replace' ? 'warning' : 'muted'}>
            {t(hints[mode])}
          </p>
        </fieldset>
      )}
      {retaining && (
        <p className="warning text-xs">
          {t('Merge keeps omitted ports open. To remove permissions, choose Replace.')}
        </p>
      )}
      <DetectedRules facts={facts} showEmpty={!!canChoose} conflicts={conflicts} />
      {preserved && plan.issues.includes('networkConflict') && (
        <p className="warning text-xs">
          {t('To keep this firewall, go back and turn off Docker installation.')}
        </p>
      )}
    </div>
  )
}
