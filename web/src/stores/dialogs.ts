import { create } from 'zustand'
import type { Server } from '@/types'
type Dialog = { type: 'add' | 'search' } | { type: 'edit' | 'delete'; server: Server }
export const useDialogs = create<{ dialog?: Dialog }>(() => ({}))
export const openDialog = (dialog: Dialog) => useDialogs.setState({ dialog })
export const closeDialog = () => useDialogs.setState({ dialog: undefined })
export const addServer = () => openDialog({ type: 'add' })
