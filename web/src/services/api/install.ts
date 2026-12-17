import type { Enrollment } from './contracts'

export function installCommand({ token, sha256 }: Enrollment) {
  const digest = /^[a-f0-9]{64}$/
  if (!digest.test(token) || !digest.test(sha256)) throw new Error('Invalid enrollment')
  const installer = 'https://panel.example.invalid/projects/engicloud/install/install.sh'
  return `printf '%s\\n' '${token}' | sudo sh -c 'set -eu; f=$(mktemp); trap "rm -f $f" EXIT; curl -fsS --max-time 30 ${installer} -o "$f"; echo "${sha256}  $f" | sha256sum -c - >/dev/null; sh "$f"'`
}
