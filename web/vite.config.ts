import { fileURLToPath, URL } from 'node:url'
import { defineConfig } from 'vite'
import tailwindcss from '@tailwindcss/vite'
import react from '@vitejs/plugin-react'

export default defineConfig({
  server: process.env.ENGICLOUD_DEV_CORE
    ? { proxy: { '/api/v1': { target: process.env.ENGICLOUD_DEV_CORE, ws: true } } }
    : undefined,
  plugins: [react(), tailwindcss()],
  resolve: { alias: { '@': fileURLToPath(new URL('./src', import.meta.url)) } },
  build: {
    assetsInlineLimit: 0,
    rollupOptions: {
      output: {
        manualChunks(id) {
          if (id.includes('/@tanstack/')) return 'tanstack'
          if (id.includes('/react-dom/') || id.includes('/react/') || id.includes('/scheduler/'))
            return 'react'
          if (id.includes('/@radix-ui/') || id.includes('/cmdk/')) return 'ui'
          if (id.includes('/echarts/')) return 'echarts'
          if (id.includes('/zrender/')) return 'zrender'
        },
      },
    },
  },
})
