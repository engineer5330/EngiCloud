import { useT } from '@/locales'
import { Button } from './button'
export function Pager({
  page,
  total,
  change,
  limit = 25,
}: {
  page: number
  total: number
  change: (page: number) => void
  limit?: number
}) {
  const t = useT()
  const pages = Math.max(1, Math.ceil(total / limit))
  if (page === 1 && pages === 1) return null
  return (
    <div className="row wrap">
      <Button disabled={page === 1} onClick={() => change(page - 1)}>
        {t('Previous page')}
      </Button>
      <span className="mono">
        {page} / {pages}
      </span>
      <Button disabled={page >= pages} onClick={() => change(page + 1)}>
        {t('Next page')}
      </Button>
    </div>
  )
}
