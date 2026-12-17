import { create } from 'zustand'
import type { Settings } from '@/types'
import { services } from '@/services/api'

interface Preferences {
  settings: Settings
  update: (patch: Partial<Settings>) => Promise<void>
}
export const usePreferences = create<Preferences>((set, get) => ({
  settings: {} as Settings,
  update: async (patch) => {
    const settings = { ...get().settings, ...patch }
    await services.settings.save(settings)
    set({ settings })
  },
}))
export const useSetting = <K extends keyof Settings>(name: K) =>
  usePreferences((state) => state.settings[name])
export const update = (patch: Partial<Settings>) => usePreferences.getState().update(patch)
export const initSettings = async () =>
  usePreferences.setState({ settings: await services.settings.load() })
