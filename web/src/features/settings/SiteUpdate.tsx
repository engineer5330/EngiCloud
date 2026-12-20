import { useState, type FormEvent } from 'react'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Download, RefreshCw } from 'lucide-react'
import { Field, Modal, Submit } from '@/components/ui'
import { Button } from '@/components/ui/button'
import { useT, type Key } from '@/locales'
import { isLive, services } from '@/services/api'
import type { SiteUpdate } from '@/services/api/siteUpdate'

const queryKey = ['site-update']
const messages: Record<SiteUpdate['status'], Key> = {
  available: 'Update available',
  current: 'The site is up to date.',
  requiresCore: 'Update EngiCloud Core separately before updating the site.',
  pending: 'The build has not passed all GitHub checks yet. Try again later.',
  disabled: 'The site update service is not configured.',
  busy: 'A check or update is in progress. Try again later.',
  stale: 'The site or build has changed. Check for updates again.',
  failed: 'Could not confirm the update. Check for updates again.',
  unavailable: 'Could not check GitHub for updates. Try again later.',
  updated: isLive ? 'Site updated. Reload the page to use the new version.' : 'Site update simulated.',
}

function Revisions({ result, full = false }: { result: SiteUpdate; full?: boolean }) {
  const t = useT()
  const revisions: [Key, string | undefined][] = [
    ['Installed revision', result.current],
    ['New revision', result.revision !== result.current ? result.revision : undefined],
    ['Build commit', full ? result.site : undefined],
  ]
  return (
    <dl className="flex flex-wrap gap-x-8 gap-y-3 text-sm">
      {revisions.map(
        ([label, value]) =>
          value && (
            <div className="min-w-0" key={label}>
              <dt className="muted">{t(label)}</dt>
              <dd className="mono text-xs break-words">{full ? value : value.slice(0, 12)}</dd>
            </div>
          ),
      )}
    </dl>
  )
}

export default function SiteUpdatePanel() {
  const t = useT(),
    client = useQueryClient()
  const { data, isFetching, error, refetch } = useQuery({
    queryKey,
    queryFn: services.siteUpdate.check,
    enabled: false,
    networkMode: 'always',
    retry: false,
    throwOnError: false,
    gcTime: 0,
  })
  const [confirm, setConfirm] = useState(false)
  const [applying, setApplying] = useState(false)
  const [problem, setProblem] = useState<Key>()
  const result = isFetching || error ? undefined : data
  const available = result?.status === 'available'
  function close() {
    setConfirm(false)
    setProblem(undefined)
  }
  async function apply(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!available || applying) return
    const form = event.currentTarget
    setApplying(true)
    setProblem(undefined)
    // Send the password directly and clear it before awaiting Core. Never cache it as a mutation.
    try {
      const pending = services.siteUpdate.apply(
        result,
        String(new FormData(form).get('currentPassword') ?? ''),
      )
      form.reset()
      client.setQueryData(queryKey, await pending)
      close()
    } catch (err) {
      const code = err instanceof Error ? err.message : ''
      if (code === '403' || code === '429') {
        setProblem(
          code === '403' ? 'Check the current owner password.' : 'Too many attempts. Try again later.',
        )
        return
      }
      client.setQueryData<SiteUpdate>(queryKey, { status: 'failed' })
      close()
    } finally {
      setApplying(false)
    }
  }
  return (
    <section className="panel padded stack">
      <h2>{t('Site update')}</h2>
      <p className={isLive ? 'muted' : 'notice'}>
        {t(
          isLive
            ? 'Only the web panel will change. Core and agents stay on their current versions.'
            : 'Demo only. No requests to GitHub or changes to the site.',
        )}
      </p>
      <div role="status" className="empty:hidden">
        {isFetching && t('Checking for updates…')}
        {error &&
          t(error.message === '429' ? 'Too many attempts. Try again later.' : messages.unavailable)}
        {result && t(messages[result.status])}
      </div>
      {result && (result.current || result.revision) && <Revisions result={result} />}
      <div className="row wrap">
        <Button onClick={() => refetch()} disabled={isFetching || applying}>
          <RefreshCw className={isFetching ? 'animate-spin' : undefined} />
          {t('Check for updates')}
        </Button>
        {available && (
          <Button variant="default" disabled={applying} onClick={() => setConfirm(true)}>
            <Download />
            {t('Update from GitHub')}
          </Button>
        )}
        {isLive && result?.status === 'updated' && (
          <Button variant="default" onClick={() => window.location.reload()}>
            {t('Reload page')}
          </Button>
        )}
      </div>
      {available && confirm && (
        <Modal
          title={t('Confirm site update')}
          description={t(
            isLive
              ? 'Install this GitHub build for all users of the web panel?'
              : 'Demo only. No requests to GitHub or changes to the site.',
          )}
          className="narrow"
          onClose={() => {
            if (!applying) close()
          }}
        >
          <form className="stack" autoComplete="off" onSubmit={apply}>
            <Revisions result={result} full />
            {isLive && (
              <Field label={t('Current owner password')}>
                <input
                  required
                  type="password"
                  name="currentPassword"
                  autoComplete="current-password"
                  maxLength={256}
                  disabled={applying}
                />
              </Field>
            )}
            {problem && (
              <p role="alert" className="danger">
                {t(problem)}
              </p>
            )}
            <div className="actions wrap">
              <Button onClick={close} disabled={applying}>
                {t('Cancel')}
              </Button>
              <Submit busy={applying}>{t(applying ? 'Updating…' : 'Confirm update')}</Submit>
            </div>
          </form>
        </Modal>
      )}
    </section>
  )
}
