// Render the real panel against the benchmark's temporary loopback Core.
// Only static resources are supplied from the selected production build.
import { chromium } from '../web/node_modules/@playwright/test/index.mjs'
import { readFileSync } from 'node:fs'
import { resolve, sep } from 'node:path'

const { session, id, port, dist } = JSON.parse(readFileSync(0, 'utf8'))
const origin = 'http://127.0.0.1:' + Number(port)
const browser = await chromium.launch({ channel: process.env.PW_CHANNEL || undefined })
try {
  const durations = []
  for (let run = 0; run < 3; run++) {
    const context = await browser.newContext({ reducedMotion: 'reduce' })
    const page = await context.newPage()
    let history = false
    let errors = 0
    page.on('pageerror', () => errors++)
    page.on('response', response => {
      if (response.url().includes('/api/v1/history?') && response.ok()) history = true
      if (response.status() >= 400) errors++
    })
    await page.addInitScript(key => sessionStorage.setItem('engicloud:session', key), session)
    await page.route('**/*', route => {
      const url = new URL(route.request().url())
      if (url.origin !== origin) return route.abort()
      if (url.pathname.startsWith('/api/v1/')) return route.continue()
      const asset = url.pathname.startsWith('/assets/') ? url.pathname.slice(1) : 'index.html'
      const path = resolve(dist, asset)
      if (!path.startsWith(resolve(dist) + sep)) return route.abort()
      return route.fulfill({ path })
    })
    await page.goto(origin + '/servers/' + encodeURIComponent(id))
    await page.locator('canvas').first().waitFor({ state: 'visible' })
    const elapsed = await page.evaluate(() => new Promise(resolve =>
      requestAnimationFrame(() => requestAnimationFrame(() => resolve(performance.now())))))
    if (!history || errors) throw Error('Chart or API load failed')
    durations.push(elapsed)
    await context.close()
  }
  console.log(Math.round(durations.sort((a, b) => a - b)[1]))
} finally {
  await browser.close()
}
