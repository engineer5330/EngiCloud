import { describe, expect, it } from 'vitest'
import { installCommand } from './install'
const invite = { id: 'test', token: 'a'.repeat(64), sha256: '0'.repeat(64), expiresAt: 0 }
describe('agent installer', () => {
  it('checks the downloaded installer before enrollment and never puts tickets in URLs', () => {
    const command = installCommand(invite)
    expect(command).toContain('sha256sum -c -')
    expect(command.indexOf('sha256sum')).toBeLessThan(command.indexOf('sh "$f"'))
    expect(command.split('| sudo')[1]).not.toContain(invite.token)
    expect(command).not.toContain('\n')
  })
  it('rejects malformed shell input', () => {
    expect(() => installCommand({ ...invite, token: "'" })).toThrow()
    expect(() => installCommand({ ...invite, sha256: '$PATH' })).toThrow()
  })
})
