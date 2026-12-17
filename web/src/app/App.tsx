import { useLayoutEffect } from 'react'

import { QueryClientProvider } from '@tanstack/react-query'
import { RouterProvider } from '@tanstack/react-router'
import { Provider } from '@radix-ui/react-tooltip'
import { MotionConfig } from 'motion/react'
import { Toaster } from 'sonner'
import { router } from '@/routes/router'
import { client } from '@/hooks/data'
import { useSetting } from '@/stores/preferences'
import { useTheme } from '@/hooks/theme'
import '@fontsource-variable/geist'
import '@fontsource-variable/geist-mono'
import '@/app/styles.css'

export default function App() {
  const theme = useTheme(),
    lang = useSetting('locale'),
    compact = useSetting('compact'),
    title = useSetting('title')
  useLayoutEffect(() => {
    document.documentElement.dataset.theme = theme
    document.documentElement.lang = lang
    document.documentElement.dataset.compact = String(compact)
    document.title = title
  }, [theme, lang, compact, title])
  return (
    <MotionConfig reducedMotion="user">
      <QueryClientProvider client={client}>
        <Provider delayDuration={350}>
          <RouterProvider router={router} />
          <Toaster theme={theme} position="bottom-right" closeButton />
        </Provider>
      </QueryClientProvider>
    </MotionConfig>
  )
}
