import { describe, expect, it, vi } from 'vitest'
import type { Request } from './contracts'
import { siteUpdateApi } from './siteUpdate'

const build = { current: 'a'.repeat(40), revision: 'b'.repeat(40), site: 'c'.repeat(40) }
const available = { status: 'available', ...build }
const updated = { status: 'updated', ...build, current: build.revision }

describe('site update', () => {
  it('checks manually and posts only the three approved SHAs and password', async () => {
    const request = vi
      .fn<Request>()
      .mockResolvedValueOnce({ ...available, extra: 'ignored' })
      .mockResolvedValueOnce(updated)
    const api = siteUpdateApi(request)
    expect(request).not.toHaveBeenCalled()
    const result = await api.check()
    expect(request).toHaveBeenNthCalledWith(1, '/site-update/check', 'POST', {})
    expect(result).toEqual(available)
    if (result.status !== 'available') throw new Error('Expected a build')
    const currentPassword = 'disposable-test-value'
    expect(await api.apply(result, currentPassword)).toEqual(updated)
    expect(request).toHaveBeenNthCalledWith(2, '/site-update/apply', 'POST', {
      ...build,
      currentPassword,
    })
  })

  it.each([
    { current: 'a'.repeat(39) },
    { revision: 'x'.repeat(40) },
    { revision: build.current },
    { site: undefined },
    { site: 'C'.repeat(40) },
    { site: [build.site] },
    { status: 'unknown' },
  ])('does not offer an unverified build (%j)', async (fields) => {
    const request = vi.fn<Request>().mockResolvedValue({ ...available, ...fields })
    expect(await siteUpdateApi(request).check()).toEqual({ status: 'unavailable' })
  })

  it.each([{ current: build.current }, { revision: build.current }, { site: 'e'.repeat(40) }])(
    'does not report success for a different installed build (%j)',
    async (fields) => {
      const request = vi.fn<Request>().mockResolvedValue({ ...updated, ...fields })
      expect(await siteUpdateApi(request).apply(build, '')).toEqual({ status: 'failed' })
    },
  )

  it('discards unexpected fields in service messages', async () => {
    const request = vi
      .fn<Request>()
      .mockResolvedValue({ status: 'requiresCore', current: 'bad', extra: 'ignored' })
    expect(await siteUpdateApi(request).check()).toEqual({ status: 'requiresCore' })
  })
})
