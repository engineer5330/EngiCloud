import { test, expect, type Page } from '@playwright/test'
const button = (page: Page, name: string) => page.getByRole('button', { name, exact: true })
const errors = new WeakMap<Page, string[]>()
test.beforeEach(({ page }) => {
  const log: string[] = []
  errors.set(page, log)
  page.on('console', (message) => {
    if (['error', 'warning'].includes(message.type())) log.push(message.text())
  })
  page.on('pageerror', (error) => log.push(error.message))
  page.on('request', (request) => {
    const url = new URL(request.url())
    if (
      url.protocol.startsWith('http') &&
      (url.host !== 'localhost:5173' || url.pathname.startsWith('/api/'))
    )
      log.push('Unexpected demo network request')
  })
})
test.afterEach(({ page }) => expect(errors.get(page)).toEqual([]))

test('monitor wizard, pause, resume, check, duplicate and delete', async ({ page }) => {
  await page.goto('/monitors')
  const dialog = page.getByRole('dialog')
  const action = (name: string) => dialog.getByRole('button', { name, exact: true })
  await button(page, 'Create monitor').press('Enter')
  await dialog.getByLabel('Name', { exact: true }).fill('Demo probe')
  await dialog.getByLabel('Resource address').fill('https://example.com')
  await action('Continue').click()
  await dialog.getByLabel('Allowed HTTP codes').fill('200, 204')
  await action('Continue').click()
  await action('Create monitor').click()
  await expect(page.getByRole('heading', { name: 'Demo probe', exact: true })).toBeVisible()
  const menu = async (name: string) => {
    await button(page, 'Actions Demo probe').click()
    await page.getByRole('menuitem', { name, exact: true }).click()
  }
  await menu('Check now')
  await expect(page.getByText('Check simulated')).toBeVisible()
  await menu('Pause')
  await expect(page.locator('.monitoring .badge').first()).toHaveText('Paused')
  await menu('Resume')
  await expect(page.locator('.monitoring .badge').first()).toHaveText('Up')
  await menu('Duplicate')
  await expect(dialog.getByLabel('Resource address')).toHaveValue('https://example.com')
  await page.keyboard.press('Escape')
  await menu('Delete monitor')
  await action('Delete').click()
  await expect(page).toHaveURL(/\/monitors$/)
  await expect(page.getByText('Demo probe')).toHaveCount(0)
})
test('filter incidents and inspect the exact monitor time without acknowledging on comment', async ({
  page,
}) => {
  await page.goto('/monitors')
  await page.getByLabel('Status', { exact: true }).selectOption('down')
  await page.getByLabel('Type', { exact: true }).selectOption('https')
  await expect(page.locator('.monitor-table tbody tr')).toHaveCount(1)
  const slider = page.getByRole('slider')
  await slider.focus()
  await slider.press('Home')
  await expect(slider).toHaveAttribute('aria-valuenow', '1')
  await page.getByRole('link', { name: 'Gateway' }).click()
  await button(page, 'Incidents').click()
  await page.getByRole('link', { name: 'HTTP error' }).click()
  const dialog = page.getByRole('dialog')
  await dialog.getByLabel('Owner comment').fill('Investigating')
  await button(page, 'Add comment').click()
  await expect(dialog.locator('.incident-log')).toContainText('Investigating')
  await expect(button(page, 'Acknowledge')).toBeVisible()
  await dialog.getByRole('link', { name: 'View chart' }).click()
  await expect(
    page.getByRole('region', { name: 'Response time', exact: true }).locator('canvas'),
  ).toBeVisible()
  for (const range of ['1H', '6H', '24H', '7D', '30D', '90D']) {
    await button(page, range).press('Enter')
    await expect(button(page, range)).toHaveAttribute('aria-pressed', 'true')
  }
})
test('systemd selection validates custom units and maintenance can be removed', async ({ page }) => {
  await page.goto('/servers/de-01')
  await button(page, 'Services').click()
  await button(page, 'Select services').click()
  const modal = page.getByRole('dialog')
  await modal.getByLabel('Custom unit').fill('../bad.service')
  await expect(button(page, 'Add')).toBeDisabled()
  await modal.getByLabel('Custom unit').fill('worker@1.service')
  await button(page, 'Add').click()
  await button(page, 'Save changes').click()
  await expect(page.getByRole('heading', { name: 'worker@1.service' })).toBeVisible()
  await page.goto('/maintenance')
  await button(page, 'Schedule maintenance').click()
  await modal.getByLabel('Name', { exact: true }).fill('API maintenance')
  await modal.getByRole('combobox', { name: 'Monitors', exact: true }).selectOption('gateway')
  await button(page, 'Create').click()
  await expect(page.getByRole('heading', { name: 'API maintenance' })).toBeVisible()
  await button(page, 'Delete API maintenance').click()
  await modal.getByRole('button', { name: 'Delete', exact: true }).click()
  await expect(page.getByRole('heading', { name: 'API maintenance' })).toHaveCount(0)
})
test('response charts stay inside the viewport while resizing to mobile', async ({ page }) => {
  await page.setViewportSize({ width: 1920, height: 960 })
  await page.goto('/monitors/gateway?section=response')
  const plot = page.locator('.plot').first()
  const canvas = plot.locator('canvas').first()
  await expect(canvas).toBeVisible()
  expect(await canvas.evaluate((node) => node.clientWidth)).toBeGreaterThan(360)

  // Capture layout before ResizeObserver updates the desktop canvas.
  const widths = await page.evaluateHandle(() => {
    const measured: number[] = []
    window.addEventListener('resize', () => measured.push(document.documentElement.scrollWidth), {
      once: true,
    })
    return measured
  })
  await page.setViewportSize({ width: 360, height: 960 })
  await expect.poll(() => widths.jsonValue()).toEqual([360])
  await expect(canvas).toHaveJSProperty('clientWidth', await plot.evaluate((node) => node.clientWidth))
})

for (const ru of [false, true]) {
  test('responsive monitoring in ' + (ru ? 'Russian' : 'English'), async ({ page }, info) => {
    test.setTimeout(90000)
    if (ru) {
      await page.emulateMedia({ reducedMotion: 'reduce', colorScheme: 'light' })
      await page.goto('/settings?section=appearance')
      await button(page, 'System').click()
      await page.getByRole('switch', { name: 'Compact mode' }).click()
      await page.getByRole('switch', { name: 'Privacy mode' }).click()
      await page.locator('.settings-nav').getByText('General').click()
      await page.getByLabel('Language').selectOption('ru')
      await button(page, 'Save changes').click()
      await expect(page.locator('html')).toHaveAttribute('lang', 'ru')
    }
    for (const [path, label] of [
      ['monitors', 'list'],
      ['monitors/gateway?section=response', 'response'],
      ['monitors/edge?section=certificate', 'certificate'],
      ['monitors/gateway?section=history', 'history'],
      ['servers/de-01?metric=service&resource=nginx.service', 'services'],
      ['maintenance', 'maintenance'],
    ] as const) {
      await page.goto('/' + path)
      await expect(page.locator('main h1')).toBeVisible()
      if (label === 'list') await expect(page.locator('.monitor-table')).toBeVisible()
      if (label === 'response') await expect(page.locator('canvas').first()).toBeVisible()
      if (label === 'services') await expect(page.locator('.unit-history')).toBeVisible()
      if (label === 'history') await expect(page.locator('.data-table')).toBeVisible()
      if (ru) await expect(page.locator('main')).not.toContainText(/\.example\.com|192\.0\.2\.10/)
      for (const width of [360, 390, 768, 1024, 1440, 1920]) {
        await page.setViewportSize({ width, height: 960 })
        await page.evaluate(() => document.fonts.ready)
        expect(
          await page.evaluate(() => document.documentElement.scrollWidth),
          label + ' ' + width,
        ).toBeLessThanOrEqual(width)
        await page.screenshot({ path: info.outputPath(label + '-' + width + '.png') })
      }
    }
  })
}
