import { createMock } from '../mock'
import type { Services } from './contracts'
export const config = {
  source: import.meta.env.VITE_DATA_SOURCE || 'mock',
  api: import.meta.env.VITE_API_URL || '/api/v1',
  ws: import.meta.env.VITE_WS_URL || '/ws',
}
function connect(): Services {
  if (config.source === 'mock') return createMock()
  throw new Error('Unsupported VITE_DATA_SOURCE')
}
export const services = connect()
