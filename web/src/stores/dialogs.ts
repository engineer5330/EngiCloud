import { create } from 'zustand'
import type { Server, ServerInfo } from '@/types'
import type { SetupDefaults } from '@/features/setup/model'
type Dialog =
  | { type: 'add'; initial?: ServerInfo }
  | { type: 'search' }
  | { type: 'edit' | 'delete'; server: Server }
  | {
      type: 'setup'
      initial?: ServerInfo
      server?: Server
      retry?: SetupDefaults
      firewallOnly?: boolean
    }
  | { type: 'report'; id: string; serverId?: string }
export const useDialogs = create<{ dialog?: Dialog }>(() => ({}))
export const openDialog = (dialog: Dialog) => useDialogs.setState({ dialog })
export const closeDialog = () => useDialogs.setState({ dialog: undefined })
export const addServer = () => openDialog({ type: 'add' })
