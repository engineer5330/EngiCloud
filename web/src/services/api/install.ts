import type { Enrollment } from './contracts'

export function installerOrigin(origin = window.location.origin) {
  if (
    !/^https:\/\/[a-z0-9.-]+$/.test(origin) &&
    !/^http:\/\/(localhost|127\.0\.0\.1)(:\d+)?$/.test(origin)
  )
    throw new Error('Invalid installer origin')
  return origin
}

export function installCommand({ token, sha256 }: Enrollment, origin = window.location.origin) {
  const digest = /^[a-f0-9]{64}$/
  if (!digest.test(token) || !digest.test(sha256)) throw new Error('Invalid enrollment')
  const installer = installerOrigin(origin) + '/projects/engicloud/install/install.sh'
  return `printf '%s\\n' '${token}' | sudo sh -c 'set -eu; f=$(mktemp); trap "rm -f $f" EXIT; curl -fsS --max-time 30 ${installer} -o "$f"; echo "${sha256}  $f" | sha256sum -c - >/dev/null; sh "$f"'`
}
