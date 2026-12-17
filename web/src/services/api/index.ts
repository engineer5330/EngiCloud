import { createMock } from '../mock'
import { createApi } from './real'
import type { Services } from './contracts'
export const config = {
  source: import.meta.env.VITE_DATA_SOURCE || 'mock',
  api: import.meta.env.VITE_API_URL || import.meta.env.BASE_URL + 'api/v1',
}
export const isLive = config.source === 'api'
function connect(): Services {
  if (config.source === 'mock') return createMock()
  if (isLive) return createApi(config.api)
  throw new Error('Unsupported VITE_DATA_SOURCE')
}
export const services = connect()
