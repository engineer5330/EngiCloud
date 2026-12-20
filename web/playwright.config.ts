import { defineConfig, type PlaywrightTestConfig } from '@playwright/test'
import { resolve } from 'node:path'

const managedCore = process.env.ENGICLOUD_MANAGED_CORE === '1'

function servers(): PlaywrightTestConfig['webServer'] {
  if (managedCore) {
    const data = process.env.ENGICLOUD_TEST_DATA
    if (!data) throw new Error('Missing temporary Core directory')
    const core = 'http://127.0.0.1:18081'
    return [
      {
        command: 'cargo run --locked -p engicloud-core',
        url: core + '/api/v1/session',
        timeout: 600000,
        env: {
          ENGICLOUD_DATA: data,
          ENGICLOUD_SITE_UPDATE_SOCKET: resolve(data, 'site-update.sock'),
          ENGICLOUD_INSTALLER: resolve('../agent/install.sh'),
          ENGICLOUD_BIND: '127.0.0.1:18081',
        },
      },
      {
        command: 'pnpm exec vite --host 127.0.0.1 --port 15173 --strictPort',
        url: 'http://127.0.0.1:15173',
        env: { VITE_DATA_SOURCE: 'api', VITE_API_URL: '/api/v1', ENGICLOUD_DEV_CORE: core },
      },
    ]
  }
  if (process.env.ENGICLOUD_URL) return undefined
  return {
    command: 'pnpm dev --strictPort',
    url: 'http://localhost:5173',
    reuseExistingServer: !process.env.CI,
    env: { VITE_DATA_SOURCE: 'mock' },
  }
}

export default defineConfig({
  testDir: 'tests',
  testMatch: managedCore ? '**/core.spec.ts' : undefined,
  testIgnore: managedCore ? [] : ['**/core.spec.ts'],
  outputDir: managedCore ? 'test-results/core' : 'test-results',
  forbidOnly: !!process.env.CI,
  workers: 1,
  retries: 0,
  reporter: 'list',
  use: {
    baseURL: 'http://localhost:5173',
    channel: process.env.PW_CHANNEL || undefined,
    viewport: { width: 1440, height: 1000 },
  },
  webServer: servers(),
})
