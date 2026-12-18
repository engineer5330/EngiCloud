import type { PortRule } from './setup'

export function sameRule(a: PortRule, b: PortRule) {
  return a.port === b.port && a.protocol === b.protocol && a.source === b.source
}
// Canonical bit prefixes keep aliases and overlapping networks out of one
// port's allow list. The server independently validates every rule.
export function network(source: string): string | undefined {
  if (source === 'any') return ''
  const [ip, mask, extra] = source.split('/')
  if (extra !== undefined) return
  let bits: string
  const v6 = ip.includes(':')
  if (v6) {
    const parts = ip.split('::')
    if (parts.length > 2) return
    const groups = parts.map((part) => (part ? part.split(':') : []))
    const size = groups.flat().length
    if ((parts.length === 1 && size !== 8) || (parts.length === 2 && size >= 8)) return
    const words = [...groups[0], ...Array<string>(8 - size).fill('0'), ...(groups[1] ?? [])]
    if (words.some((w) => !/^[a-f\d]{1,4}$/i.test(w))) return
    bits = words.map((w) => parseInt(w, 16).toString(2).padStart(16, '0')).join('')
    if (bits.startsWith('11111111') || bits.startsWith('0'.repeat(80) + '1'.repeat(16))) return
  } else {
    const bytes = ip.split('.')
    if (bytes.length !== 4 || bytes.some((b) => !/^(0|[1-9]\d{0,2})$/.test(b) || +b > 255)) return
    bits = bytes.map((b) => (+b).toString(2).padStart(8, '0')).join('')
    if (bits.startsWith('1110')) return
  }
  const n = mask === undefined ? bits.length : Number(mask)
  if (
    (mask !== undefined && !/^[1-9]\d{0,2}$/.test(mask)) ||
    n > bits.length ||
    !bits.includes('1') ||
    bits.slice(n).includes('1')
  )
    return
  return (v6 ? '6' : '4') + bits.slice(0, n)
}

export function validRules(rules: PortRule[]) {
  if (rules.length > 32) return false
  const sources: string[] = []
  return rules.every((r, i) => {
    const bits = network(r.source)
    if (
      bits === undefined ||
      !Number.isInteger(r.port) ||
      r.port < 1 ||
      r.port > 65535 ||
      (r.protocol === 'tcp' && [2375, 2376].includes(r.port))
    )
      return false
    sources.push(bits)
    return !rules
      .slice(0, i)
      .some(
        (p, j) =>
          p.port === r.port &&
          p.protocol === r.protocol &&
          (bits.startsWith(sources[j]) || sources[j].startsWith(bits)),
      )
  })
}
