import { Field, Switch } from '@/components/ui'
import { useT } from '@/locales'
import { usePreferences } from '@/stores/preferences'
import type { Settings, Resource, Thresholds, Threshold } from '@/types'

const labels = {
  cpu: 'CPU',
  memory: 'RAM',
  disk: 'Disk',
  inodes: 'Inodes',
  pressure: 'Resource pressure',
} as const
const resources = Object.keys(labels) as Resource[]
function initial(prefs: Settings, key: Resource): Threshold {
  const warning = key === 'pressure' ? 20 : key === 'inodes' ? 90 : prefs[key]
  return (
    prefs.thresholds?.[key] ?? {
      warning,
      critical: key === 'pressure' ? 50 : Math.min(100, warning + 5),
      recovery: key === 'pressure' ? 10 : Math.max(0, warning - 5),
      duration: 0,
      closeDelay: 0,
    }
  )
}
export function ThresholdFields({
  rules = {},
  onChange,
  local = false,
}: {
  rules?: Thresholds
  onChange: (rules: Thresholds) => void
  local?: boolean
}) {
  const t = useT(),
    settings = usePreferences((s) => s.settings)
  return (
    <div className="thresholds stack">
      {resources.map((key) => {
        const rule = rules[key] ?? initial(settings, key)
        const legacy = !local && !rules[key] && (key === 'cpu' || key === 'memory' || key === 'disk')
        const legacyMax = legacy && rule.warning === 100
        const name = t(labels[key])
        const fields = [
          ['warning', 'Warning (%)', 1, legacyMax ? 100 : 99],
          ['critical', 'Critical (%)', rule.warning + 1, 100],
          ['recovery', 'Recovery (%)', 0, rule.warning],
          ['duration', 'Duration (s)', 0, 86400],
          ['closeDelay', 'Close delay (s)', 0, 86400],
        ] as const
        function patch(k: keyof Threshold, n: number) {
          const next = { ...rule, [k]: n }
          if (k === 'warning' && Number.isFinite(n)) {
            next.critical = Math.min(100, Math.max(n + 1, rule.critical))
            next.recovery = Math.min(n, rule.recovery)
          }
          onChange({ ...rules, [key]: next })
        }
        return (
          <fieldset key={key}>
            <legend>{name}</legend>
            {legacy && (
              <p className="muted text-xs mb-2">
                {t('Legacy warning only. Edit this rule to enable the other thresholds.')}
              </p>
            )}
            {local && (
              <div className="setting-row">
                <span className="muted">{t('Use global settings')}</span>
                <Switch
                  label={name + ' · ' + t('Use global settings')}
                  checked={!rules[key]}
                  onChange={(inherit) => {
                    const next = { ...rules }
                    if (inherit) delete next[key]
                    else
                      next[key] = {
                        ...rule,
                        warning: Math.min(rule.warning, 99),
                        recovery: Math.min(rule.recovery, 99),
                      }
                    onChange(next)
                  }}
                />
              </div>
            )}
            {(!local || rules[key]) && (
              <div className="threshold-grid">
                {fields.map(([field, label, min, max]) => (
                  <Field key={field} label={t(label)}>
                    <input
                      type="number"
                      disabled={legacyMax && field !== 'warning'}
                      required
                      aria-label={field === 'warning' ? name + ' (%)' : name + ' · ' + t(label)}
                      min={Number.isFinite(min) ? min : 0}
                      max={Number.isFinite(max) ? max : 100}
                      value={Number.isFinite(rule[field]) ? rule[field] : ''}
                      onChange={(e) => patch(field, e.currentTarget.valueAsNumber)}
                    />
                  </Field>
                ))}
              </div>
            )}
          </fieldset>
        )
      })}
    </div>
  )
}
