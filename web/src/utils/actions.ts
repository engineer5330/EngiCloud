import { toast } from 'sonner'
import { translate } from '@/locales'
import { usePreferences } from '@/stores/preferences'
export async function copy(value: string) {
  const t = translate(usePreferences.getState().settings.locale)
  try {
    await navigator.clipboard.writeText(value)
    toast.success(t('Copied'))
  } catch {
    toast.error(t('Could not copy'))
  }
}
export function reportError() {
  toast.error(translate(usePreferences.getState().settings.locale)('Something went wrong'))
}
