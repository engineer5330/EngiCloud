import { toast } from 'sonner'
import { useServers } from '@/hooks/data'
import { useT } from '@/locales'
import type { ServerInfo } from '@/types'

export function clean<T extends ServerInfo>(v: T) {
  return {
    ...v,
    name: v.name.trim(),
    provider: v.provider.trim(),
    city: v.city.trim(),
    tags: [...new Set(v.tags.map((s) => s.trim()).filter(Boolean))],
  }
}
export function useNameCheck() {
  const { data } = useServers(),
    t = useT()
  return (name: string, id?: string) => {
    const valid = !data?.some((s) => s.id !== id && s.name.toLowerCase() === name.trim().toLowerCase())
    if (!valid) toast.error(t('Enter a unique server name'))
    return valid
  }
}
