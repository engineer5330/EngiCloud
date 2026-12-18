import { describe, expect, it } from 'vitest'
import { cleanProfile, standard, validRules } from './model'
import type { PortRule } from '@/services/api/setup'

const rule = (source: string, port = 443): PortRule => ({ port, source, protocol: 'tcp' })

describe('inbound policy', () => {
  it('validates networks, ports and overlaps before requesting access', () => {
    for (const source of ['192.0.2.0/24', '198.51.100.55', '2001:db8::/64', '2001:db8::1', 'any'])
      expect(validRules([rule(source)])).toBe(true)
    for (const source of [
      'bad',
      '1.2.3.4.5',
      '256.2.1.0',
      '127.1',
      '192.0.2.5/24',
      '192.0.2.0/33',
      '000.0.0.0',
      '::ffff:192.0.2.2',
      '::ffff:c000:201',
      '::/0',
      '2001::db8::',
      '2001:db8::1/64',
      '2001:db8::/129',
      'fe80::1%en0',
      ':::',
      '0.0.0.0/0',
      '224.0.0.1',
      'ff02::1',
      '192.0.2.1/32/32',
    ])
      expect(validRules([rule(source)]), source).toBe(false)
    for (const port of [0, 1.5, 2375, 2376, 65536]) expect(validRules([rule('any', port)])).toBe(false)
    expect(validRules([rule('192.0.2.0/24'), rule('192.0.2.7')])).toBe(false)
    expect(validRules([rule('any'), rule('192.0.2.7')])).toBe(false)
    expect(validRules([rule('2001:db8::1'), rule('2001:0db8:0:0:0:0::1/128')])).toBe(false)
    expect(validRules([rule('192.0.2.0/24'), rule('2001:db8::1')])).toBe(true)
    expect(validRules([rule('any'), { ...rule('any'), protocol: 'udp' }])).toBe(true)
    expect(validRules(Array.from({ length: 33 }, (_, i) => rule('any', i + 1)))).toBe(false)
  })
  it('does not submit stale rules when the firewall is disabled', () => {
    expect(cleanProfile({ ...standard, firewall: false, rules: [rule('any')] }).rules).toEqual([])
    expect(cleanProfile({ ...standard, rules: [rule(' ')] }).rules).toEqual([rule('any')])
  })
})
