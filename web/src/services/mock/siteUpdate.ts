import type { SiteUpdateService } from '../api/siteUpdate'

export function siteUpdateSimulation(): SiteUpdateService {
  let current = 'bc71d84a60'.repeat(4)
  const revision = '26dfb1ce82'.repeat(4)
  const site = 'a337e90c5d'.repeat(4)
  return {
    async check() {
      return { status: current === revision ? 'current' : 'available', current, revision, site }
    },
    async apply(build) {
      if (build.current !== current || build.revision !== revision || build.site !== site)
        return { status: 'stale' }
      current = revision
      return { status: 'updated', current, revision, site }
    },
  }
}
