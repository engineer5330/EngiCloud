import { useState } from 'react'
import { Plus, X, Trash2, ShieldCheck, Box, KeyRound, Shield, Save } from 'lucide-react'
import { toast } from 'sonner'
import { Button } from '@/components/ui/button'
import { Field, IconButton, Select, Switch } from '@/components/ui'
import { useT, type Key } from '@/locales'
import { useSetting, update } from '@/stores/preferences'
import type { PortRule, SetupProfile } from '@/services/api/setup'
import { cleanProfile, standard, validRules } from './model'

function Templates({ value, change }: { value: SetupProfile; change: (p: SetupProfile) => void }) {
  const saved = useSetting('setupProfiles') ?? [],
    t = useT()
  const [name, rename] = useState(''),
    [saving, begin] = useState(false),
    [busy, wait] = useState(false)
  const title = name.trim()
  const duplicate = saved.some((s) => s.name.toLowerCase() === title.toLowerCase())
  async function store(remove?: string) {
    wait(true)
    try {
      // Hardening must always be a fresh decision for the selected host.
      const profile = cleanProfile({ ...value, disableRoot: false, disablePassword: false })
      const setupProfiles = remove
        ? saved.filter((s) => s.name !== remove)
        : [...saved, { name: title, profile }]
      await update({ setupProfiles })
      toast.success(t('Changes saved'))
      rename('')
      begin(false)
    } catch {
      toast.error(t('Something went wrong'))
    } finally {
      wait(false)
    }
  }
  return (
    <div className="setup-templates">
      <div className="row wrap">
        <div className="row wrap flex-1">
          <Button size="sm" onClick={() => change(standard)}>
            {t('Standard')}
          </Button>
          {saved.map((entry) => (
            <span key={entry.name} className="template-pair">
              <Button size="sm" onClick={() => change(entry.profile)}>
                {entry.name}
              </Button>
              <IconButton
                label={t('Delete') + ' ' + entry.name}
                disabled={busy}
                onClick={() => void store(entry.name)}
              >
                <X />
              </IconButton>
            </span>
          ))}
        </div>
        {saved.length < 12 && (
          <Button size="sm" variant="ghost" onClick={() => begin(!saving)} aria-expanded={saving}>
            <Save />
            {t('Save profile')}
          </Button>
        )}
      </div>
      {saving && (
        <div className="stack">
          <div className="row">
            <input
              maxLength={40}
              value={name}
              placeholder={t('Profile name')}
              aria-label={t('Profile name')}
              onChange={(e) => rename(e.target.value)}
            />
            <Button
              size="sm"
              disabled={!title || duplicate || busy || !validRules(cleanProfile(value).rules)}
              onClick={() => void store()}
            >
              {t('Save')}
            </Button>
          </div>
          <span className="text-xs muted">
            {t(
              duplicate
                ? 'Choose a unique profile name.'
                : 'Profiles exclude sign-in details and SSH restrictions.',
            )}
          </span>
        </div>
      )}
    </div>
  )
}

function Rules({ rules, change }: { rules: PortRule[]; change: (rules: PortRule[]) => void }) {
  const t = useT(),
    privacy = useSetting('privacy')
  const patch = (i: number, part: Partial<PortRule>) =>
    change(rules.map((rule, k) => (i === k ? { ...rule, ...part } : rule)))
  const quick = [80, 443].map((port) => ({
    port,
    active: rules.some((r) => r.port === port && r.protocol === 'tcp' && r.source === 'any'),
  }))
  function toggle(port: number, active: boolean) {
    if (active)
      change(rules.filter((r) => r.port !== port || r.protocol !== 'tcp' || r.source !== 'any'))
    else change([...rules, { port, protocol: 'tcp', source: 'any' }])
  }
  return (
    <div className="setup-rules">
      <div className="row wrap">
        <span className="muted mr-auto text-xs">{t('Additional inbound rules')}</span>
        {quick.map(({ port, active }) => (
          <Button
            size="sm"
            key={port}
            className={active ? 'chosen' : ''}
            aria-pressed={active}
            disabled={!active && rules.length >= 32}
            onClick={() => toggle(port, active)}
          >
            {port === 80 ? 'HTTP' : 'HTTPS'} · {port}
          </Button>
        ))}
      </div>
      {rules.map((r, i) => (
        <div key={i} className="setup-rule">
          <Field label={t('Port')}>
            <input
              type="number"
              value={r.port || ''}
              min={1}
              max={65535}
              required
              onChange={(e) => patch(i, { port: Number(e.target.value) })}
            />
          </Field>
          <Field label={t('Protocol')}>
            <Select
              options={[
                ['tcp', 'TCP'],
                ['udp', 'UDP'],
              ]}
              value={r.protocol}
              onChange={(e) => patch(i, { protocol: e.target.value === 'udp' ? 'udp' : 'tcp' })}
            />
          </Field>
          <Field label={t('Source')}>
            <input
              type={privacy ? 'password' : 'text'}
              autoComplete="off"
              value={r.source === 'any' ? '' : r.source}
              maxLength={45}
              placeholder={t('Any IP or CIDR')}
              onChange={(e) => patch(i, { source: e.target.value || 'any' })}
            />
          </Field>
          <IconButton
            variant="ghost"
            label={t('Remove rule') + ' ' + (i + 1)}
            onClick={() => change(rules.filter((_, j) => i !== j))}
          >
            <Trash2 />
          </IconButton>
        </div>
      ))}
      <Button
        size="sm"
        disabled={rules.length >= 32}
        className="self-start"
        onClick={() => change([...rules, { port: 0, protocol: 'tcp', source: 'any' }])}
      >
        <Plus />
        {t('Add rule')}
      </Button>
      <span className="muted text-xs">
        {t('The actual SSH port stays open. Leave the source blank for all addresses.')}
      </span>
    </div>
  )
}

export function Profile({
  value,
  change,
  harden,
  firewallOnly,
}: {
  value: SetupProfile
  change: (p: SetupProfile) => void
  harden: boolean
  firewallOnly: boolean
}) {
  const t = useT()
  function toggle(
    key: Exclude<keyof SetupProfile, 'rules'>,
    icon: typeof ShieldCheck,
    label: Key,
    hint: Key,
  ) {
    const Icon = icon
    return (
      <div className="setup-toggle">
        <Icon aria-hidden className="muted" />
        <div>
          <h3>{t(label)}</h3>
          <p className="text-xs muted">{t(hint)}</p>
        </div>
        <Switch label={t(label)} checked={value[key]} onChange={(v) => change({ ...value, [key]: v })} />
      </div>
    )
  }
  return (
    <>
      {!firewallOnly && <Templates value={value} change={change} />}
      <div className="setup-options">
        {!firewallOnly &&
          toggle(
            'updates',
            ShieldCheck,
            'Security updates',
            'Install Ubuntu security fixes and enable automatic updates.',
          )}
        {!firewallOnly &&
          toggle(
            'docker',
            Box,
            'Docker Engine and Compose',
            'Use the official Docker repository and enable startup at boot.',
          )}
        {firewallOnly ? (
          <h3 className="row">
            <Shield />
            {t('UFW and Docker rules')}
          </h3>
        ) : (
          toggle(
            'firewall',
            Shield,
            'UFW firewall',
            'Choose whether to preserve, merge or replace the rules after the SSH check.',
          )
        )}
        {value.firewall && <Rules rules={value.rules} change={(rules) => change({ ...value, rules })} />}
        {!firewallOnly &&
          harden &&
          toggle(
            'disablePassword',
            KeyRound,
            'Disable password sign-in',
            'Keep SSH key access and disable keyboard-interactive login.',
          )}
        {!firewallOnly &&
          harden &&
          toggle(
            'disableRoot',
            KeyRound,
            'Disable root SSH sign-in',
            'Require a separate administrator with sudo access.',
          )}
      </div>
      {!firewallOnly && !harden && (
        <div className="text-xs muted">
          {t('To restrict SSH sign-in, use a non-root administrator with an SSH key.')}
        </div>
      )}
    </>
  )
}
