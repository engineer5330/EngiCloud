import type { Connection } from './contracts'

export function connectionStatus(
  online: boolean,
  socketReady: boolean,
  age: number,
  interval: number,
  failed: boolean,
): Connection {
  if (!online || (failed && age > Math.max(30000, interval * 3000))) return 'Connection lost'
  if (failed || age > Math.max(15000, interval * 2000 + 3000)) return 'Stale data'
  return socketReady ? 'Connected' : 'Reconnecting'
}
