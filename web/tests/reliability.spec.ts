import { expect, test, type Page } from '@playwright/test'

const errors = new WeakMap<Page, string[]>()
test.beforeEach(({ page }) => {
  const log: string[] = []
  errors.set(page, log)
  page.on('pageerror', (e) => log.push(e.message))
  page.on('console', (m) => {
    if (['warning', 'error'].includes(m.type())) log.push(m.text())
  })
  page.on('request', (r) => {
    const url = new URL(r.url())
    if (
      url.protocol.startsWith('http') &&
      (url.host !== 'localhost:5173' || url.pathname.startsWith('/api/'))
    )
      log.push('Unexpected network request in demo: ' + url.pathname)
  })
})
test.afterEach(({ page }) => {
  expect(errors.get(page)).toEqual([])
})
const button = (page: Page, name: string) => page.getByRole('button', { name, exact: true })
const chart = (page: Page, name: string) => page.getByRole('region', { name, exact: true })

test('detailed history across all ranges and keyboard series controls', async ({ page }) => {
  await page.goto('/servers/de-01')
  const cpu = chart(page, 'CPU time')
  await expect(cpu.locator('tbody tr')).toHaveCount(5)
  for (const range of ['1H', '6H', '24H', '7D', '30D', 'Live']) {
    const choice = button(page, range)
    await choice.press('Enter')
    await expect(choice).toHaveAttribute('aria-pressed', 'true')
    await expect(cpu.locator('thead th')).toHaveText(['%', 'Latest', 'Min', 'Avg', 'Max'])
    await expect(cpu.locator('tbody td')).toHaveCount(20)
    await expect(cpu).not.toContainText('—')
  }
  const user = cpu.getByRole('button', { name: 'User' })
  await user.press('Space')
  await expect(user).toHaveAttribute('aria-pressed', 'false')
  await page.keyboard.press('Tab')
  await expect(cpu.getByRole('button', { name: 'System' })).toBeFocused()
  await expect(chart(page, 'Resource pressure (PSI, avg10)').locator('tbody tr')).toHaveCount(3)
  await expect(chart(page, 'OOM kills').locator('tbody td')).toHaveText(['0', '0', '0', '0'])
})

test('per-interface counters, TCP and mount selection', async ({ page }) => {
  await page.goto('/servers/de-01')
  await button(page, 'Network').click()
  const network = page.getByRole('combobox', { name: 'Interface' })
  await expect(network).toHaveValue('eth0')
  await expect(
    page.locator('.data-table tr').filter({ hasText: 'lo' }).filter({ hasText: '127.0.0.1' }),
  ).toContainText('Excluded')
  await network.press('ArrowDown')
  await expect(network).toHaveValue('lo')
  const rates = chart(page, 'Interface speed').locator('tbody tr td:first-of-type')
  await expect(rates).toHaveCount(2)
  const [rx, tx] = await rates.allTextContents()
  expect(Number(rx)).toBeGreaterThan(0)
  expect(rx).toBe(tx)
  await expect(chart(page, 'Packet counters').locator('tbody tr')).toHaveCount(2)
  await expect(chart(page, 'TCP states').locator('tbody th')).toHaveText([
    'TIME_WAIT',
    'CLOSE_WAIT',
    'SYN_SENT',
    'SYN_RECV',
  ])
  await expect(chart(page, 'Interface traffic').locator('tbody td')).toHaveCount(8)
  await expect(page.getByRole('heading', { name: /Daily traffic/ })).toBeVisible()
  await expect(page.locator('.quota-figures dd')).toHaveCount(5)
  await button(page, 'Storage').click()
  const mount = page.getByRole('combobox', { name: 'Mount point' })
  await expect(mount).toHaveValue('/')
  const total = chart(page, 'Inodes').locator('tbody td').first()
  await expect(total).toHaveText(String(80 * 62000))
  await mount.selectOption('/data')
  await expect(total).toHaveText(String(400 * 62000))
  await expect(chart(page, 'IOPS').locator('tbody td')).toHaveCount(4)
})

test('server sort and combined filters survive reload, privacy excludes IP searches', async ({
  page,
}) => {
  await page.goto('/servers')
  const rows = page.locator('.server-table tbody tr')
  await button(page, 'Server').click()
  await button(page, 'Server').click()
  await button(page, 'Filters').click()
  await page.getByLabel('Tags').selectOption('production')
  const query = page.getByPlaceholder('Search servers…')
  await query.fill('de-')
  await expect(rows.locator('.name')).toHaveText(['DE-02', 'DE-01'])
  await page.reload()
  await expect(query).toHaveValue('de-')
  await expect(page.locator('th[aria-sort="descending"]')).toHaveText('Server')
  await expect(rows.locator('.name')).toHaveText(['DE-02', 'DE-01'])
  await query.fill('192.0.2.24')
  await expect(rows.locator('.name')).toHaveText(['DE-02'])
  await button(page, 'Hide IP addresses').click()
  await expect(query).toHaveValue('')
  expect(await page.evaluate(() => sessionStorage.getItem('engicloud:list'))).not.toContain('192.0.2.24')
  await query.fill('192.0.2.24')
  await expect(page.getByText('No matching servers')).toBeVisible()
  await button(page, 'Clear filters').click()
  await expect(rows).toHaveCount(8)
  await expect(rows.first()).toContainText('US-01')
  await expect(rows.filter({ hasText: 'NL-01' }).locator('.server-reason')).toHaveText('CPU 94%')
  await expect(rows.filter({ hasText: 'DE-01' }).locator('.server-reason')).toContainText(
    'nginx.service',
  )
  await expect(rows.filter({ hasText: 'RU-01' })).toContainText('No agent reports')
})

test('incident filters, availability, keyboard drill-down and return to live charts', async ({
  page,
}) => {
  await page.goto('/incidents')
  const interval = page.getByLabel('Monitoring interval')
  for (const count of [30, 7, 1]) {
    await interval.selectOption(String(count))
    await expect(page.locator('.timeline [tabindex]')).toHaveCount(count)
  }
  await page.getByLabel('Server', { exact: true }).selectOption('ru-01')
  await expect(page.locator('.timeline .critical')).toHaveCount(1)
  await expect(page.locator('.availability .mono')).toHaveText(/^97\.\d{3}%$/)
  await page.getByLabel('Server', { exact: true }).selectOption('de-02')
  await expect(page.locator('.availability .mono')).toHaveText('100.000%')
  await page.getByPlaceholder('Search incidents…').fill('High memory')
  await page.getByLabel('Type', { exact: true }).selectOption('memory')
  await page.getByLabel('Severity', { exact: true }).selectOption('warning')
  await page.getByLabel('Status', { exact: true }).selectOption('resolved')
  await page.getByLabel('End date').fill('2000-01-01')
  await expect(page.getByText('No incidents', { exact: true })).toBeVisible()
  await page.getByLabel('End date').fill('2099-01-01')
  await page.getByLabel('Start date').fill('2000-01-01')
  await expect(page.locator('.event-table tbody tr')).toHaveCount(1)
  const memory = button(page, 'High memory usage')
  await memory.press('Enter')
  const modal = page.getByRole('dialog')
  await expect(modal).toContainText('91%')
  await page.keyboard.press('Escape')
  await expect(modal).toBeHidden()
  await memory.press('Enter')
  await modal.getByRole('link', { name: 'View chart' }).press('Enter')
  await expect(page).toHaveURL(/servers\/de-02\?.*metric=memory/)
  await expect(page.locator('.metric-chart').first()).toHaveAttribute('aria-label', 'Memory usage')
  await expect(page.locator('.metric-chart').first().locator('canvas')).toBeVisible()
  await expect(button(page, '1H')).toHaveAttribute('aria-pressed', 'true')
  await button(page, 'Back to live data').press('Enter')
  await expect(page).toHaveURL(/servers\/de-02$/)
  await expect(button(page, 'Live')).toHaveAttribute('aria-pressed', 'true')
})

test('threshold inheritance, local override and quota validation survive reload', async ({ page }) => {
  await page.goto('/settings?section=notifications')
  await page.getByLabel('Inodes (%)').fill('83')
  await page.getByLabel('Inodes · Duration (s)').fill('15')
  await button(page, 'Save changes').click()
  await expect(page.getByText('Changes saved')).toBeVisible()
  await page.goto('/servers/de-01')
  const settings = page.locator('.tabs').getByText('Settings')
  const expand = page.getByText('Override global thresholds')
  const inherit = page.getByRole('switch', { name: 'Inodes · Use global settings' })
  await settings.click()
  await expand.press('Enter')
  await expect(inherit).toHaveAttribute('aria-checked', 'true')
  await inherit.press('Space')
  await expect(page.getByLabel('Inodes (%)')).toHaveValue('83')
  await expect(page.getByLabel('Inodes · Duration (s)')).toHaveValue('15')
  await page.getByLabel('Inodes (%)').fill('78')
  const levels = page.getByLabel('Alert levels (%)')
  await levels.fill('80, 80, 100')
  await button(page, 'Save changes').click()
  await expect(levels).toBeFocused()
  expect(await levels.evaluate((el: HTMLInputElement) => el.validity.customError)).toBe(true)
  await levels.fill('50, 90, 100')
  await button(page, 'Save changes').click()
  await expect(page.getByText('Changes saved')).toBeVisible()
  await page.reload()
  await settings.click()
  await expand.click()
  await expect(inherit).toHaveAttribute('aria-checked', 'false')
  await expect(page.getByLabel('Inodes (%)')).toHaveValue('78')
  await button(page, 'Network').click()
  await expect(levels).toHaveValue('50, 90, 100')
})

for (const russian of [false, true]) {
  test(
    'responsive reliability views in ' + (russian ? 'Russian' : 'English'),
    async ({ page }, info) => {
      if (russian) {
        await page.emulateMedia({ reducedMotion: 'reduce', colorScheme: 'light' })
        await page.goto('/settings?section=appearance')
        await button(page, 'System').click()
        await page.getByRole('switch', { name: 'Compact mode' }).click()
        await page.getByRole('switch', { name: 'Privacy mode' }).click()
        await page.locator('.settings-nav').getByText('General').click()
        await page.getByLabel('Language').selectOption('ru')
        await page.getByLabel('Network units').selectOption('bits')
        await button(page, 'Save changes').click()
        await expect(page.locator('html')).toHaveAttribute('lang', 'ru')
      }
      await page.goto('/servers/de-01')
      await expect(page.locator('html')).toHaveAttribute('data-theme', russian ? 'light' : 'dark')
      await expect(page.locator('html')).toHaveAttribute('data-compact', String(russian))
      await button(page, russian ? 'Сеть' : 'Network').click()
      const speed = chart(page, russian ? 'Скорость интерфейса' : 'Interface speed')
      await expect(speed.locator('thead th').first()).toHaveText(russian ? /b\/s$/ : /B\/s$/)
      if (russian) await expect(page.locator('.details')).not.toContainText(/192\.0\.2\.10|127\.0\.0\.1/)
      for (const width of [360, 390, 768, 1024, 1440, 1920]) {
        await page.setViewportSize({ width, height: 960 })
        await speed.scrollIntoViewIfNeeded()
        await expect(speed.locator('canvas')).toBeVisible()
        await page.evaluate(() => document.fonts.ready)
        await page.screenshot({ path: info.outputPath('network-' + width + '.png') })
        expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(
          width,
        )
        expect(
          await page
            .locator('.metric-stats,.quota-figures,.chart-resource')
            .evaluateAll((elements) =>
              elements.filter((el) => el.scrollWidth > el.clientWidth + 1).map((el) => el.className),
            ),
        ).toEqual([])
      }
      if (russian) {
        await page.emulateMedia({ colorScheme: 'dark' })
        await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark')
      }
      await page.goto('/settings?section=diagnostics')
      await expect(
        page.getByRole('heading', { name: russian ? 'Диагностика Core' : 'Core diagnostics' }),
      ).toBeVisible()
      await expect(page.getByText(russian ? 'Демоданные' : 'Demo data', { exact: true })).toBeVisible()
      await expect(page.locator('.pairs')).toContainText('WAL')
    },
  )
}

test('changing notification delay preserves the legacy 100% CPU warning', async ({ page }) => {
  await page.goto('/settings?section=notifications')
  const delay = page.getByLabel('Notification delay (seconds)')
  await expect(delay).toBeVisible()
  const key = 'engicloud:monitor:1'
  await page.evaluate((key) => {
    const db = JSON.parse(localStorage.getItem(key)!)
    db.settings.cpu = 100
    delete db.settings.thresholds
    localStorage.setItem(key, JSON.stringify(db))
  }, key)
  await page.reload()
  await expect(page.getByLabel('CPU (%)')).toHaveValue('100')
  await delay.fill('123')
  await button(page, 'Save changes').click()
  await expect(page.getByText('Changes saved')).toBeVisible()
  await page.reload()
  await expect(delay).toHaveValue('123')
  const settings = await page.evaluate((key) => JSON.parse(localStorage.getItem(key)!).settings, key)
  expect(settings.cpu).toBe(100)
  expect(settings.thresholds?.cpu).toBeUndefined()
})
