import { QueryClient } from '@tanstack/react-query'
export const client = new QueryClient({
  defaultOptions: {
    queries: {
      staleTime: Infinity,
      retry: 1,
      gcTime: 120000,
      throwOnError: (_error, query) => query.state.data === undefined,
    },
  },
})
