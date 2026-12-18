import { describe, expect, it } from 'vitest'
import { installCommand } from './install'
const origin = 'https://panel.example.org'
const invite = { id: 'test', token: 'a'.repeat(64), sha256: '0'.repeat(64), expiresAt: 0 }
describe('agent installer', () => {
  it('checks the downloaded installer before enrollment and never puts tickets in URLs', () => {
    const command = installCommand(invite, origin)
    expect(command).toContain(origin + '/projects/engicloud/install/install.sh')
    expect(command).toContain('sha256sum -c -')
    expect(command.indexOf('sha256sum')).toBeLessThan(command.indexOf('sh "$f"'))
    expect(command.split('| sudo')[1]).not.toContain(invite.token)
    expect(command).not.toContain('\n')
  })
  it('rejects insecure origins, credentials and shell syntax', () => {
    for (const host of [
      'http://example.org',
      'https://user@example.org',
      origin + '/$(id)',
      origin + "'",
    ]) {
      expect(() => installCommand(invite, host)).toThrow()
    }
  })
  it('rejects malformed shell input', () => {
    expect(() => installCommand({ ...invite, token: "'" }, origin)).toThrow()
    expect(() => installCommand({ ...invite, sha256: '$PATH' }, origin)).toThrow()
  })
})
