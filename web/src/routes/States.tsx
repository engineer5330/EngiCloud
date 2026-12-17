import { Link } from '@tanstack/react-router'
import { useT } from '@/locales'
import { Empty } from '@/components/ui'
import { Button } from '@/components/ui/button'
import { client } from '@/hooks/data'

export function Failure({ reset }: { reset: () => void }) {
  const t = useT()
  return (
    <Empty title={t('Something went wrong')}>
      <Button
        onClick={() => {
          void client.resetQueries()
          reset()
        }}
      >
        {t('Retry')}
      </Button>
    </Empty>
  )
}
export function NotFound() {
  const t = useT()
  return (
    <Empty title={t('Page not found')}>
      <Link to="/">{t('Return to overview')}</Link>
    </Empty>
  )
}
