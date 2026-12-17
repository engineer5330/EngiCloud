import type { ReactNode } from 'react'
import type { Key } from '@/locales'
import { useT } from '@/locales'

export function DataTable({ headers, rows }: { headers: Key[]; rows: ReactNode[][] }) {
  const t = useT()
  return (
    <div className="table-shell">
      <table className="data-table">
        <thead>
          <tr>
            {headers.map((key) => (
              <th key={key}>{t(key)}</th>
            ))}
          </tr>
        </thead>
        <tbody>
          {rows.map((row, i) => (
            <tr key={i}>
              {row.map((cell, j) => (
                <td key={headers[j]} data-label={t(headers[j])}>
                  {cell}
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  )
}
export function Pairs({ pairs }: { pairs: [Key, ReactNode][] }) {
  const t = useT()
  return (
    <dl className="pairs">
      {pairs.map(([k, v]) => (
        <div key={k}>
          <dt>{t(k)}</dt>
          <dd>{v}</dd>
        </div>
      ))}
    </dl>
  )
}
