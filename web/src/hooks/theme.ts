import { useSyncExternalStore } from 'react'
import { useSetting } from '@/stores/preferences'
const media = window.matchMedia('(prefers-color-scheme: dark)')
function subscribe(fn: () => void) {
  media.addEventListener('change', fn)
  return () => media.removeEventListener('change', fn)
}
export function useTheme() {
  const dark = useSyncExternalStore(subscribe, () => media.matches)
  const theme = useSetting('theme')
  return theme === 'system' ? (dark ? 'dark' : 'light') : theme
}
