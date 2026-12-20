import type { Request } from './contracts'

export interface SiteBuild {
  current: string
  revision: string
  site: string
}
export type SiteUpdate =
  | ({ status: 'available' | 'updated' } & SiteBuild)
  | ({
      status:
        'current' | 'requiresCore' | 'pending' | 'disabled' | 'busy' | 'stale' | 'failed' | 'unavailable'
    } & Partial<SiteBuild>)

export interface SiteUpdateService {
  check(): Promise<SiteUpdate>
  apply(build: SiteBuild, currentPassword: string): Promise<SiteUpdate>
}

function sha(value: unknown): value is string {
  return typeof value === 'string' && /^[a-f0-9]{40}$/.test(value)
}

function isObject(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === 'object'
}

// Only expose known fields. Never enable confirmation for a partial or malformed build.
function result(response: unknown, approved?: SiteBuild): SiteUpdate {
  const invalid: SiteUpdate = { status: approved ? 'failed' : 'unavailable' }
  if (!isObject(response)) return invalid
  const { status, current, revision, site } = response
  switch (status) {
    case 'available':
      if (!approved && sha(current) && sha(revision) && sha(site) && current !== revision)
        return { status, current, revision, site }
      break
    case 'updated':
      if (approved && current === approved.revision && revision === current && site === approved.site)
        return { status, current, revision, site }
      break
    case 'current':
    case 'requiresCore':
    case 'pending':
    case 'disabled':
    case 'busy':
    case 'stale':
    case 'failed':
    case 'unavailable':
      if (status === 'current' && current && revision && current !== revision) return invalid
      return {
        status,
        current: sha(current) ? current : undefined,
        revision: sha(revision) ? revision : undefined,
        site: sha(site) ? site : undefined,
      }
  }
  return invalid
}

export function siteUpdateApi(
  request: (...args: Parameters<Request>) => Promise<unknown>,
): SiteUpdateService {
  return {
    async check() {
      return result(await request('/site-update/check', 'POST', {}))
    },
    async apply({ current, revision, site }, currentPassword) {
      const build = { current, revision, site }
      const response = await request('/site-update/apply', 'POST', {
        ...build,
        currentPassword,
      })
      return result(response, build)
    },
  }
}
