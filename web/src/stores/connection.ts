import { create } from 'zustand'
import type { Connection } from '@/services/api/contracts'
export const useConnection = create<{ state: Connection }>(() => ({ state: 'Connected' }))
export function setConnection(state: Connection) {
  if (useConnection.getState().state !== state) useConnection.setState({ state })
}
