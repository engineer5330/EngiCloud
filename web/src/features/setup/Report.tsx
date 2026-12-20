import { useEffect, useState } from 'react'
import {
  Check,
  Circle,
  Clock3,
  LoaderCircle,
  ShieldCheck,
  ShieldAlert,
  X,
  History,
  ArrowUpRight,
  RotateCcw,
} from 'lucide-react'
import { Link } from '@tanstack/react-router'
import { Button } from '@/components/ui/button'
import { Modal, Skeleton } from '@/components/ui'
import { useT, type Key } from '@/locales'
import { useSetup } from '@/hooks/data'
import { closeDialog, openDialog } from '@/stores/dialogs'
import { usePreferences, useSetting } from '@/stores/preferences'
import { dateTime } from '@/utils/format'
import { masked } from '@/utils/metrics'
import { isLive } from '@/services/api'
import {
  running,
  type SetupPlan,
  type FirewallChoice,
  type SetupJob,
  type SshTarget,
  type PortRule,
  type HostFacts,
} from '@/services/api/setup'
import type { Server } from '@/types'
import {
  problem,
  sameRule,
  stepNames,
  modeLabels,
  stepAdvice,
  stepElapsed,
  elapsedText,
  setupDefaults,
} from './model'
import { DetectedRules, FirewallReview } from './Firewall'

const statusText: Record<SetupJob['status'], Key> = {
  running: 'In progress',
  restoring: 'Restoring access',
  done: 'Setup complete',
  failed: 'Needs attention',
}
function RulesSummary({ rules, sshPort }: { rules: PortRule[]; sshPort?: number }) {
  const t = useT(),
    privacy = useSetting('privacy')
  return (
    <div className="setup-ports">
      {sshPort && (
        <span className="tag">
          <ShieldCheck />
          {'SSH · ' + sshPort + '/TCP'}
        </span>
      )}
      {rules.map((r, i) => (
        <span className="tag mono" key={i}>
          {r.port}/{r.protocol.toUpperCase()} ·{' '}
          {r.source === 'any' ? t('Any IP') : masked(r.source, privacy)}
        </span>
      ))}
    </div>
  )
}

function Facts({ facts, preview = false }: { facts: HostFacts; preview?: boolean }) {
  const t = useT()
  const listening = (facts.listeners ?? []).filter(
    (p) => p.protocol !== 'tcp' || p.port !== facts.sshPort,
  )
  const rows = [
    ['Operating system', 'Ubuntu ' + facts.release + ' · ' + facts.arch],
    ['SSH port', facts.sshPort + '/TCP'],
    ['Docker Engine', facts.docker || '—'],
    ['Docker Compose', facts.compose || '—'],
    ['UFW firewall', t(facts.ufw ? 'Enabled' : 'Disabled')],
    ['Automatic updates', t(facts.updatesEnabled ? 'Enabled' : 'Disabled')],
  ] as const
  return (
    <div className="setup-section">
      <dl className="setup-facts">
        {rows.map(([key, v]) => (
          <div key={key}>
            <dt>{t(key)}</dt>
            <dd>{v}</dd>
          </div>
        ))}
      </dl>
      {facts.passwordDisabled && (
        <span className="success text-xs">{t('SSH password sign-in disabled')}</span>
      )}
      {facts.rootDisabled && <span className="success text-xs">{t('Root SSH sign-in disabled')}</span>}
      {listening.length > 0 && (
        <span className="muted text-xs">
          {t('Listening ports')} · {ports(listening)}
        </span>
      )}
      {!!facts.published.length && (
        <span className="muted text-xs">
          {t('Docker host ports')} · {facts.published.join(', ')}
        </span>
      )}
      {!!facts.docker && (
        <span className={'text-xs ' + (facts.dockerGuard ? 'success' : 'warning')}>
          {t(
            facts.dockerGuard
              ? 'Docker forwarding rules verified'
              : 'Docker forwarding is not managed by EngiCloud.',
          )}
        </span>
      )}
      {preview && facts.reboot && (
        <span className="warning text-xs">{t('Reboot recommended. The server will stay online.')}</span>
      )}
    </div>
  )
}
function ports(list: HostFacts['listeners']) {
  return list.map((v) => v.port + '/' + v.protocol.toUpperCase()).join(', ')
}
function Steps({ plan, job, now }: { plan: SetupPlan; job?: SetupJob; now?: number }) {
  const t = useT()
  return (
    <ol className="setup-steps">
      {plan.steps.map((step) => {
        const done = job?.completed.includes(step),
          current = step === job?.current
        const ms = job && now != null ? stepElapsed(job, step, now) : undefined
        const undone =
          done && job?.problem === 'restored' && (step === 'firewall' || step === 'hardening')
        const Icon = undone
          ? RotateCcw
          : done
            ? Check
            : current
              ? job?.status === 'failed'
                ? X
                : LoaderCircle
              : Circle
        return (
          <li
            key={step}
            data-status={undone ? 'restoring' : done ? 'complete' : current ? job?.status : 'waiting'}
          >
            <Icon className={current && !done && job && running(job) ? 'animate-spin' : ''} />
            <span className="step-name">
              {t(stepNames[step])}
              {undone && <span className="tag">{t('Rolled back')}</span>}
            </span>
            {job && <span className="step-duration mono">{ms == null ? '—' : elapsedText(ms, t)}</span>}
          </li>
        )
      })}
    </ol>
  )
}
export function TargetSummary({ name, target }: { name: string; target: SshTarget }) {
  const privacy = useSetting('privacy')
  return (
    <div className="setup-summary">
      <h3>{name}</h3>
      <span className="mono muted">
        {target.user}@{masked(target.ip, privacy)} · {target.port}
      </span>
    </div>
  )
}
export function Review({
  plan,
  selectChoice,
}: {
  plan: SetupPlan
  selectChoice: (choice: FirewallChoice) => void
}) {
  const t = useT()
  const { facts, profile, issues } = plan
  const replace = plan.firewallMode === 'replace'
  const retain =
    plan.firewallMode === 'merge' && (facts.firewallConflict || facts.firewallAudit?.inherited)
  const restricted =
    profile.firewall &&
    (!facts.ufw || (replace && (facts.firewallConflict || facts.firewallAudit?.inherited)))
      ? (facts.listeners ?? []).filter(
          (p) =>
            !(p.port === facts.sshPort && p.protocol === 'tcp') &&
            !profile.rules.some(
              (r) => r.port === p.port && r.protocol === p.protocol && r.source === 'any',
            ),
        )
      : []
  const installed = [
    profile.docker && facts.docker && facts.compose && t('Docker Engine and Compose'),
    facts.agent && !issues.includes('agentConflict') && t('Existing agent verified'),
  ].filter(Boolean)
  const removed =
    replace && !facts.firewallConflict
      ? facts.rules.filter((r) => !profile.rules.some((p) => sameRule(r, p)))
      : []
  return (
    <>
      <TargetSummary name={plan.name} target={plan.target} />
      <Facts facts={facts} preview />
      <FirewallReview plan={plan} selectChoice={selectChoice} />
      {installed.length > 0 && (
        <div className="setup-section">
          <h3>{t('Already installed')}</h3>
          {installed.map((item, i) => (
            <span key={i} className="row text-xs">
              <Check className="success" />
              {item}
            </span>
          ))}
        </div>
      )}
      {issues.length > 0 ? (
        <div className="setup-tip danger" role="alert">
          <ShieldAlert />
          <div className="stack">
            {issues.map((code) => (
              <p key={code}>{t(problem(code))}</p>
            ))}
          </div>
        </div>
      ) : (
        <>
          <div className="setup-section">
            <h3>{t('Planned changes')}</h3>
            <Steps plan={plan} />
          </div>
          {profile.firewall && (
            <div className="setup-section" key={plan.firewallMode}>
              <h3>{t(retain ? 'Permissions from the profile' : 'Allowed inbound ports')}</h3>
              <RulesSummary
                rules={profile.rules}
                sshPort={retain && facts.ufw ? undefined : facts.sshPort}
              />
              {retain && (
                <p className="muted text-xs">
                  {t(
                    'Existing UFW rules remain. Docker forwarding uses only the permissions in this plan.',
                  )}
                </p>
              )}
              {!retain && !profile.rules.length && (
                <p className="text-xs">
                  {t('Only SSH will accept new connections unless you add more ports.')}
                </p>
              )}
              <p className="muted text-xs">
                {t('If the new SSH connection fails, the server restores the previous access rules.')}
              </p>
              {restricted.length > 0 && (
                <>
                  <h3 className="warning">{t('These services may lose inbound access')}</h3>
                  <span className="mono">{ports(restricted)}</span>
                  <label className="setup-check">
                    <input type="checkbox" required />
                    {t('I approve restricting access to these ports.')}
                  </label>
                </>
              )}
              {!!removed.length && (
                <>
                  <h3 className="warning">{t('Rules to remove')}</h3>
                  <RulesSummary rules={removed} />
                </>
              )}
              {replace && (
                <label className="setup-check warning">
                  <input type="checkbox" name="replaceFirewall" required />
                  {t(
                    'I approve replacing UFW rules and allowing SSH from any IP. I have console access.',
                  )}
                </label>
              )}
            </div>
          )}
          {!profile.firewall && (profile.docker || facts.docker) && (
            <p className="warning text-xs">
              {t('The firewall will stay unchanged. Check the exposure of published Docker ports.')}
            </p>
          )}
          {(profile.disablePassword || profile.disableRoot) && (
            <label className="setup-check warning">
              <input required type="checkbox" />
              <span className="grid gap-1">
                {t('I have independent console access and approve SSH restrictions.')}
                {profile.disablePassword && <span>• {t('Disable password sign-in')}</span>}
                {profile.disableRoot && <span>• {t('Disable root SSH sign-in')}</span>}
              </span>
            </label>
          )}
          <p className="muted text-xs">
            {t('The plan is valid for 3 minutes. You can close the panel after starting.')}
          </p>
        </>
      )}
    </>
  )
}

function Countdown({ deadline, now }: { deadline: number; now: number }) {
  const seconds = Math.ceil((deadline - now) / 1000)
  if (seconds <= 0) return null
  return (
    <span className="mono">
      {' · ' + Math.floor(seconds / 60) + ':' + String(seconds % 60).padStart(2, '0')}
    </span>
  )
}

function RecoveryAlert() {
  const t = useT()
  return (
    <div className="setup-tip setup-recovery" role="alert">
      <ShieldAlert />
      <div>
        <h3>{t('Automatic access recovery is unconfirmed')}</h3>
        <p>{t(problem('unknown'))}</p>
        <p>
          {t(
            'Check SSH, UFW and the rollback service log there. Keep the recovery snapshot until you have verified access.',
          )}
        </p>
      </div>
    </div>
  )
}
function Progress({ job }: { job: SetupJob }) {
  const t = useT()
  const prefs = usePreferences((s) => s.settings)
  const active = running(job)
  const [now, setNow] = useState(Date.now)
  useEffect(() => {
    if (!active) return
    const interval = window.setInterval(() => setNow(Date.now()), 1000)
    return () => clearInterval(interval)
  }, [active])
  const elapsed = elapsedText(Math.max(0, (active ? now : job.updated) - job.started), t)
  const unconfirmed = job.problem === 'unknown'
  const failed = job.status === 'failed'
  const reboot = job.rebootRequired ?? job.result?.reboot
  const cause = job.cause ?? (job.problem === 'restored' || unconfirmed ? null : job.problem)
  const percent = Math.round((job.completed.length / job.plan.steps.length) * 100)
  const partial = job.status === 'failed' && job.completed.some((s) => s !== 'check' && s !== 'verify')
  const Icon = job.status === 'done' ? ShieldCheck : job.status === 'failed' ? ShieldAlert : Clock3
  return (
    <>
      <TargetSummary name={job.plan.name} target={job.plan.target} />
      <div className="stack setup-section">
        <div className="setup-summary text-xs muted">
          <span>
            {t('Started at')} · {dateTime(job.started, prefs, 'both')}
          </span>
          <span>
            {t('Duration')} · {elapsed}
          </span>
        </div>
        <div className="row" role="status">
          <Icon className={job.status === 'done' ? 'success' : running(job) ? 'accent' : 'warning'} />
          <h3>{t(partial ? 'Setup incomplete' : statusText[job.status])}</h3>
          <span className="mono ml-auto">{percent}%</span>
        </div>
        <div className="rail setup-rail">
          <i style={{ width: percent + '%' }} />
        </div>
        {unconfirmed && <RecoveryAlert />}
        {reboot && (
          <div className="setup-tip setup-reboot">
            <Clock3 />
            {t(
              'A reboot is required. Schedule it after verifying access. EngiCloud will not restart the server.',
            )}
          </div>
        )}
        <Steps plan={job.plan} job={job} now={now} />
        {(failed || job.status === 'restoring') && (
          <div className="setup-failure">
            <h3>
              {t('Failed step')} · {t(stepNames[job.current])}
            </h3>
            {cause && <p>{t(problem(cause))}</p>}
            <p>{t(stepAdvice[job.current])}</p>
            {job.problem === 'restored' && (
              <p className="warning" role="alert">
                {t(problem(job.problem))}
              </p>
            )}
          </div>
        )}
        {job.status === 'running' &&
          job.plan.steps.includes('agent') &&
          (job.current === 'agent' || job.current === 'finish') && (
            <p className="muted text-xs">
              {t('Core checks several valid agent reports before completing setup.')}
            </p>
          )}
        {active && (
          <p className="muted text-xs">
            {t('Automatic maintenance pauses alerts during setup and rollback.')}
          </p>
        )}
        {active && job.restoreBy && (
          <p className="warning">
            {t('Rollback deadline')} · {dateTime(job.restoreBy, prefs, 'time')}
            <Countdown deadline={job.restoreBy} now={now} />
          </p>
        )}
        {partial && job.problem !== 'restored' && !unconfirmed && (
          <p className="muted text-xs">
            {t('Completed changes remain in place. Recheck the server before retrying.')}
          </p>
        )}
      </div>
      {job.plan.firewallMode && (
        <p className="row text-xs muted">
          {t('Firewall rules')} · {t(modeLabels[job.plan.firewallMode])}
        </p>
      )}
      {job.result && (
        <>
          <Facts facts={job.result} />
          {job.result.firewallAudit || job.result.firewallConflict ? (
            <DetectedRules facts={job.result} />
          ) : (
            job.result.ufw && <RulesSummary rules={job.result.rules} sshPort={job.result.sshPort} />
          )}
        </>
      )}
    </>
  )
}

export function Report({ id, serverId }: { id: string; serverId?: string }) {
  const t = useT(),
    setup = useSetup(serverId)
  const job = setup.data?.jobs.find((j) => j.plan.id === id)
  const target = job?.plan.serverId
  return (
    <Modal title={t('Setup report')} onClose={closeDialog} className="setup-modal">
      <div className="stack">
        <div className="setup-body stack">
          {!isLive && <span className="muted text-xs">{t('Local simulation')}</span>}
          {job ? (
            <Progress job={job} />
          ) : setup.isPending ? (
            <Skeleton />
          ) : (
            <p role="alert">{t('Could not load setup history.')}</p>
          )}
        </div>
        <div className="actions wrap">
          <Button onClick={closeDialog}>{t('Close')}</Button>
          {job?.status === 'failed' && (
            <Button onClick={() => openDialog({ type: 'setup', retry: setupDefaults(job) })}>
              {t('Recheck and retry')}
            </Button>
          )}
          {target && (
            <Button asChild variant="default">
              <Link to="/servers/$id" onClick={closeDialog} params={{ id: target }}>
                {t('View details')}
                <ArrowUpRight />
              </Link>
            </Button>
          )}
        </div>
      </div>
    </Modal>
  )
}

export function SetupHistory({ server }: { server?: Server }) {
  const setup = useSetup(server?.id)
  const t = useT(),
    prefs = usePreferences((s) => s.settings)
  const jobs = setup.data?.jobs ?? [],
    [expanded, show] = useState(false)
  const active = jobs.some(running)
  const latest = jobs[0]
  const done = jobs.find((j) => j.status === 'done')
  const visible = expanded ? jobs : jobs.slice(0, 1)
  if (!latest && (!server || !setup.data?.available)) return null
  return (
    <section className="setup-history stack panel padded">
      <div className="title-row wrap">
        <h3 className="row">
          <History />
          {t(server ? 'Server setup' : 'Setup history')}
        </h3>
        <div className="row wrap">
          {jobs.length > 1 && (
            <Button size="sm" aria-expanded={expanded} onClick={() => show(!expanded)}>
              {t(expanded ? 'Collapse' : 'Show all')} · {jobs.length}
            </Button>
          )}
          {server && (
            <Button
              size="sm"
              disabled={active || !setup.data?.available}
              onClick={() => openDialog({ type: 'setup', server, retry: setupDefaults(done) })}
            >
              {t('Set up via SSH')}
            </Button>
          )}
        </div>
      </div>
      {visible.map((job) => (
        <button
          className="setup-job"
          key={job.plan.id}
          onClick={() => openDialog({ type: 'report', id: job.plan.id, serverId: server?.id })}
        >
          <span className="break-words">{job.plan.name}</span>
          <span className="muted text-xs">{dateTime(job.started, prefs, 'both')}</span>
          <span
            className={
              'row ' + (running(job) ? 'accent' : job.status === 'done' ? 'success' : 'warning')
            }
          >
            {running(job) ? <LoaderCircle className="animate-spin" /> : <span className="dot" />}
            {t(running(job) ? stepNames[job.current] : statusText[job.status])}
          </span>
          <ArrowUpRight className="muted" />
        </button>
      ))}
    </section>
  )
}
export function AccessRules({ server }: { server: Server }) {
  const t = useT(),
    setup = useSetup(server.id)
  const prefs = usePreferences((s) => s.settings)
  const jobs = setup.data?.jobs ?? []
  const job = jobs.find((j) => j.status === 'done' || j.problem === 'restored'),
    facts = job?.result
  if (!job && !setup.data?.available) return null
  return (
    <section className="stack panel padded">
      <div className="title-row wrap">
        <h2>{t('Access rules')}</h2>
        <Button
          disabled={!setup.data?.available || jobs.some(running)}
          onClick={() =>
            openDialog({ type: 'setup', server, retry: setupDefaults(job), firewallOnly: true })
          }
        >
          {t('Manage UFW')}
        </Button>
      </div>
      {jobs[0]?.problem === 'unknown' ? (
        <RecoveryAlert />
      ) : (
        jobs[0]?.status === 'failed' &&
        jobs[0].problem !== 'restored' && (
          <p className="warning">{t('Last setup failed. Recheck the current firewall over SSH.')}</p>
        )
      )}
      {facts && job ? (
        <>
          <span className="muted text-xs">
            {t('Last verified')} · {dateTime(job.updated, prefs, 'both')}
          </span>
          {facts.firewallAudit || facts.firewallConflict ? (
            <DetectedRules facts={facts} showEmpty />
          ) : facts.ufw ? (
            <RulesSummary rules={facts.rules} sshPort={facts.sshPort} />
          ) : (
            <p>{t('UFW is inactive.')}</p>
          )}
          <p className="text-xs muted">
            {t('Docker host ports')} · {facts.published.join(', ') || '—'}
          </p>
          {!!facts.docker && (
            <p className={facts.dockerGuard ? 'success' : 'warning'}>
              {t(
                facts.dockerGuard
                  ? 'Docker forwarding rules verified'
                  : 'Docker forwarding is not managed by EngiCloud.',
              )}
            </p>
          )}
        </>
      ) : (
        <p className="muted text-xs">{t('Connect over SSH to inspect and configure inbound access.')}</p>
      )}
    </section>
  )
}
