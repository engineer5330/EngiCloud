import { useState } from 'react'
import * as Tooltip from '@radix-ui/react-tooltip'
import { useNavigate, Link } from '@tanstack/react-router'
import { toast } from 'sonner'
import { Copy, Ellipsis, Pause, Play, RefreshCw, Settings, Trash2, Wrench } from 'lucide-react'
import { useT } from '@/locales'
import type { Monitor, MonitorBin } from '@/services/api/monitors'
import { usePreferences } from '@/stores/preferences'
import { dateTime, duration } from '@/utils/format'
import { Confirm, Menu, Item } from '@/components/ui'
import { Button } from '@/components/ui/button'
import { Pairs } from '@/components/ui/DataTable'
import { services, isLive } from '@/services/api'
import { client } from '@/hooks/data'
import { changed } from '@/hooks/monitoring'
import { Editor } from './Editor'
import { colors, percent, states, reason } from './model'

export function Actions({ monitor: m, detail = false }: { monitor: Monitor; detail?: boolean }) {
  const [dialog, show] = useState<'edit' | 'duplicate' | 'delete'>()
  const [busy, wait] = useState(false)
  const t = useT(),
    nav = useNavigate()
  const close = () => show(undefined)
  const { config: c, id } = m
  async function apply(op: 'check' | 'pause' | 'maintenance' | 'delete') {
    if (busy) return
    wait(true)
    try {
      if (op === 'check') {
        await services.monitors.check(id)
        toast.success(t(isLive ? 'Check queued' : 'Check simulated'))
      } else if (op === 'delete') {
        await services.monitors.remove(id)
        if (detail) await nav({ to: '/monitors' })
        await client.invalidateQueries({ queryKey: ['monitors', 'list'] })
        close()
      } else {
        await services.monitors.update(id, {
          ...c,
          ...(op === 'pause' ? { enabled: !c.enabled } : { maintenance: !c.maintenance }),
        })
        toast.success(t('Changes saved'))
      }
      if (op !== 'delete') changed('monitors', id)
    } catch (error) {
      toast.error(
        t(
          error instanceof Error && error.message === '429'
            ? 'Please wait before trying again.'
            : 'Something went wrong',
        ),
      )
    } finally {
      wait(false)
    }
  }
  return (
    <>
      <Menu
        trigger={
          <Button variant="ghost" size="icon" disabled={busy} aria-label={t('Actions') + ' ' + c.name}>
            <Ellipsis />
          </Button>
        }
      >
        <Item onClick={() => show('edit')}>
          <Settings />
          {t('Edit monitor')}
        </Item>
        {c.type !== 'heartbeat' && c.enabled && (
          <Item onClick={() => apply('check')}>
            <RefreshCw />
            {t('Check now')}
          </Item>
        )}
        <Item onClick={() => apply('pause')}>
          {c.enabled ? <Pause /> : <Play />}
          {t(c.enabled ? 'Pause' : 'Resume')}
        </Item>
        <Item onClick={() => apply('maintenance')}>
          <Wrench />
          {t(c.maintenance ? 'End manual maintenance' : 'Maintenance mode')}
        </Item>
        <Item onClick={() => show('duplicate')}>
          <Copy />
          {t('Duplicate')}
        </Item>
        <hr />
        <Item danger onClick={() => show('delete')}>
          <Trash2 />
          {t('Delete monitor')}
        </Item>
      </Menu>
      {(dialog === 'edit' || dialog === 'duplicate') && (
        <Editor
          id={dialog === 'edit' ? id : undefined}
          initial={c}
          close={close}
          saved={(newId) => {
            close()
            if (id !== newId) void nav({ to: '/monitors/$id', params: { id: newId } })
          }}
        />
      )}
      {dialog === 'delete' && (
        <Confirm
          title={t('Delete monitor')}
          description={c.name + ' · ' + t('This also removes its check history.')}
          action={t('Delete')}
          onClose={close}
          onConfirm={() => apply('delete')}
        />
      )}
    </>
  )
}
export function Badge({ status }: { status: Monitor['status'] }) {
  const t = useT()
  return (
    <span className={'badge ' + colors[status]}>
      <i className="dot" />
      {t(states[status])}
    </span>
  )
}

export function Timeline({ bins }: { bins: MonitorBin[] }) {
  const t = useT(),
    prefs = usePreferences((s) => s.settings)
  const [index, select] = useState<number>()
  if (!bins.length) return <>—</>
  const i = Math.min(index ?? bins.length - 1, bins.length - 1),
    b = bins[i]
  const stamp = (time: number) => dateTime(time, prefs, 'date') + ' ' + dateTime(time, prefs, 'time')
  const text = [
    stamp(b.start) + ' – ' + stamp(b.end),
    t(states[b.status]),
    percent(b.percent),
    t('Checks') + ' ' + b.count,
    t('Downtime') + ' ' + (b.observedMs ? duration(b.downMs, t) : '—'),
  ].join(' · ')
  return (
    <Tooltip.Root open={index !== undefined}>
      <Tooltip.Trigger asChild>
        <div
          role="slider"
          aria-label={t('Availability history')}
          tabIndex={0}
          aria-valuemin={1}
          aria-valuemax={bins.length}
          aria-valuenow={i + 1}
          aria-valuetext={text}
          className="monitor-strip"
          onFocus={() => select(index ?? bins.length - 1)}
          onBlur={() => select(undefined)}
          onPointerLeave={(e) => {
            if (e.pointerType === 'mouse') select(undefined)
          }}
          onKeyDown={(e) => {
            const next: Record<string, number> = {
              ArrowLeft: i - 1,
              ArrowRight: i + 1,
              Home: 0,
              End: bins.length - 1,
            }
            if (e.key === 'Escape') select(undefined)
            if (Object.hasOwn(next, e.key)) {
              e.preventDefault()
              select(Math.min(bins.length - 1, Math.max(0, next[e.key])))
            }
          }}
        >
          {bins.map((bin, j) => (
            <span
              key={j}
              className={colors[bin.status]}
              data-focused={index === j}
              onPointerEnter={() => select(j)}
              onClick={() => select(j)}
            />
          ))}
        </div>
      </Tooltip.Trigger>
      <Tooltip.Portal>
        <Tooltip.Content className="tooltip" sideOffset={7} collisionPadding={10}>
          {text}
        </Tooltip.Content>
      </Tooltip.Portal>
    </Tooltip.Root>
  )
}

export function CertificateCard({ monitor: m }: { monitor: Monitor }) {
  const t = useT(),
    p = usePreferences((s) => s.settings),
    c = m.certificate
  const domain = (v: string) => (p.privacy ? '••••' : v)
  const stamp = (value: number | null) => (value == null ? '—' : dateTime(value, p))
  return (
    <section className="panel padded stack">
      <div className="title-row wrap">
        <h2>
          <Link
            className="break-words"
            to="/monitors/$id"
            params={{ id: m.id }}
            search={{ section: 'certificate' }}
          >
            {m.config.name}
          </Link>
        </h2>
        {c && (
          <span
            className={
              'badge ' +
              (c.status === 'valid' ? 'success' : c.status === 'expiring' ? 'warning' : 'critical')
            }
          >
            {reason(c.status, t)}
          </span>
        )}
      </div>
      {c ? (
        <Pairs
          pairs={[
            ['Domain', domain(c.domain)],
            ['Issuer', c.issuer ?? '—'],
            ['Valid from', stamp(c.validFrom)],
            ['Valid until', stamp(c.validUntil)],
            ['Days left', c.days ?? '—'],
            ['Alternative names', domain(c.names.join(', ') || '—')],
            ['TLS version', c.tls ?? '—'],
            ['Trusted chain', c.trusted === null ? '—' : t(c.trusted ? 'Yes' : 'No')],
            ['Last check', stamp(c.checkedAt)],
            ['Certificate warnings (days)', m.config.thresholds?.join(', ') || '—'],
          ]}
        />
      ) : (
        <p className="muted">{m.error ? reason(m.error, t) : t('No data')}</p>
      )}
    </section>
  )
}
