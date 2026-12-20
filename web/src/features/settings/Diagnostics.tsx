import { useQuery } from '@tanstack/react-query'
import { Pairs } from '@/components/ui/DataTable'
import { Skeleton } from '@/components/ui'
import { Button } from '@/components/ui/button'
import { useT } from '@/locales'
import { services, isLive } from '@/services/api'
import { panelVersion } from '@/services/version'
import { usePreferences } from '@/stores/preferences'
import { bytes, dateTime, duration } from '@/utils/format'

export default function Diagnostics() {
  const t = useT(),
    prefs = usePreferences((s) => s.settings)
  const {
    data: d,
    isPending,
    refetch,
  } = useQuery({
    queryKey: ['diagnostics'],
    queryFn: services.metrics.diagnostics,
    throwOnError: false,
    refetchInterval: 30000,
  })
  if (isPending) return <Skeleton />
  if (!d)
    return (
      <div className="notice">
        {t('Diagnostics unavailable')} <Button onClick={() => refetch()}>{t('Retry')}</Button>
      </div>
    )
  return (
    <section className="panel padded stack">
      <h2>{t('Core diagnostics')}</h2>
      {!isLive && <div className="notice">{t('Demo data')}</div>}
      {!d.backupOk && (
        <div className="notice danger" role="alert">
          {t('Backup verification failed')}
        </div>
      )}
      <Pairs
        pairs={[
          ['Web Panel', panelVersion],
          ['Core version', d.version],
          ['Linux Agent', d.agentVersion],
          ['Uptime', duration(d.uptime, t)],
          ['Registered agents', d.registered],
          ['Active agents', d.active],
          ['Unavailable agents', d.unavailable],
          ['Reports since startup', d.reports],
          ['Report errors', d.errors],
          ['Database', t(d.databaseOk ? 'Connected' : 'Connection lost')],
          ['Database size', bytes(d.databaseBytes / 1e6) + ' + ' + bytes(d.walBytes / 1e6) + ' WAL'],
          ['Backups', bytes(d.backupBytes / 1e6)],
          ['Last verified backup', d.lastBackup ? dateTime(d.lastBackup, prefs) : '—'],
          ['Backup interval (h)', d.backupIntervalHours],
          ['Retention (days)', d.backupRetentionDays],
          ['Maximum copies', d.backupLimit],
        ]}
      />
    </section>
  )
}
