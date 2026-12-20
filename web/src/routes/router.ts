import {
  createRootRoute,
  createRoute,
  createRouter,
  lazyRouteComponent,
  redirect,
} from '@tanstack/react-router'
import Layout from '@/components/layout/Layout'
import Overview from '@/features/overview/Overview'
import { services } from '@/services/api'
import { Failure, NotFound } from './States'
import { Skeleton } from '@/components/ui'
import Servers from '@/features/servers/ServerList'
const root = createRootRoute({ notFoundComponent: NotFound })
const shell = createRoute({
  getParentRoute: () => root,
  id: 'layout',
  component: Layout,
  beforeLoad: () => {
    if (!services.auth.authenticated()) throw redirect({ to: '/login' })
  },
})
const parent = () => shell
const overview = createRoute({ getParentRoute: parent, path: '/', component: Overview })
const servers = createRoute({ getParentRoute: parent, path: 'servers', component: Servers })
const details = createRoute({
  getParentRoute: parent,
  path: 'servers/$id',
  validateSearch: (q): { at?: number; metric?: string; resource?: string } => ({
    at:
      typeof q.at === 'number' && Number.isSafeInteger(q.at) && q.at > 0 && q.at <= Date.now()
        ? q.at
        : undefined,
    metric: typeof q.metric === 'string' ? q.metric : undefined,
    resource: typeof q.resource === 'string' ? q.resource : undefined,
  }),
  component: lazyRouteComponent(() => import('@/features/servers/Details')),
})
const incidents = createRoute({
  getParentRoute: parent,
  path: 'incidents',
  validateSearch: (q): { incident?: string } =>
    q.incident == null ? {} : { incident: String(q.incident) },
  component: lazyRouteComponent(() => import('@/features/incidents/Incidents')),
})
const settings = createRoute({
  getParentRoute: parent,
  path: 'settings',
  validateSearch: (q): { section?: string } =>
    typeof q.section === 'string' ? { section: q.section } : {},
  component: lazyRouteComponent(() => import('@/features/settings/Settings')),
})
const login = createRoute({
  getParentRoute: () => root,
  path: 'login',
  component: lazyRouteComponent(() => import('@/features/auth/Login')),
})
export const router = createRouter({
  basepath: import.meta.env.BASE_URL,
  routeTree: root.addChildren([
    shell.addChildren([overview, servers, details, incidents, settings]),
    login,
  ]),
  scrollRestoration: true,
  defaultErrorComponent: Failure,
  defaultPendingComponent: Skeleton,
  defaultPendingMs: 150,
})
declare module '@tanstack/react-router' {
  interface Register {
    router: typeof router
  }
}
