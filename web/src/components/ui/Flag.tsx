import { countries } from 'country-flag-icons'
import { useSetting } from '@/stores/preferences'
import { useMemo } from 'react'

const flags = import.meta.glob<string>('/node_modules/country-flag-icons/3x2/*.svg', {
  query: '?url',
  import: 'default',
  eager: true,
})
export function Flag({ code }: { code: string }) {
  const locale = useSetting('locale')
  const country = new Intl.DisplayNames(locale, { type: 'region' }).of(code)
  return (
    <img
      className="flag"
      alt={country}
      title={country}
      src={flags['/node_modules/country-flag-icons/3x2/' + code + '.svg']}
    />
  )
}
export function CountrySelect({
  value,
  onChange,
  all,
  codes,
}: {
  value: string
  onChange: (code: string) => void
  all?: string
  codes?: string[]
}) {
  const locale = useSetting('locale')
  const options = useMemo(() => {
    const names = new Intl.DisplayNames(locale, { type: 'region' })
    return (codes ?? countries)
      .filter((c) => /^[A-Z]{2}$/.test(c))
      .map((c) => [c, names.of(c) ?? c])
      .sort((a, b) => a[1].localeCompare(b[1], locale))
  }, [locale, codes])
  return (
    <select value={value} onChange={(e) => onChange(e.target.value)}>
      {all && <option value="">{all}</option>}
      {options.map(([id, label]) => (
        <option value={id} key={id}>
          {label}
        </option>
      ))}
    </select>
  )
}
