import { useSyncExternalStore } from 'react'
import { useSetting } from '@/stores/preferences'
const media = window.matchMedia('(prefers-color-scheme: dark)')
const reduced = window.matchMedia('(prefers-reduced-motion: reduce)')
function subscribeMotion(fn: () => void) {
  reduced.addEventListener('change', fn)
  return () => reduced.removeEventListener('change', fn)
}
export function useNoMotion() {
  return useSyncExternalStore(subscribeMotion, () => reduced.matches)
}
function subscribe(fn: () => void) {
  media.addEventListener('change', fn)
  return () => media.removeEventListener('change', fn)
}
export function useTheme() {
  const dark = useSyncExternalStore(subscribe, () => media.matches)
  const theme = useSetting('theme')
  return theme === 'system' ? (dark ? 'dark' : 'light') : theme
}
