import { expect, test, type Locator, type Page } from '@playwright/test'

const button = (scope: Page | Locator, name: string) => scope.getByRole('button', { name, exact: true })

const issues = new WeakMap<Page, string[]>()
test.beforeEach(({ page }) => {
  const log: string[] = []
  issues.set(page, log)
  page.on('pageerror', (error) => log.push(error.message))
  page.on('console', (message) => {
    if (['warning', 'error'].includes(message.type())) log.push(message.text())
  })
  page.on('request', (request) => {
    const url = new URL(request.url())
    if (
      url.protocol.startsWith('http') &&
      (url.host !== 'localhost:5173' || url.pathname.startsWith('/api/'))
    )
      log.push('Unexpected demo network request')
  })
})
test.afterEach(({ page }) => expect(issues.get(page)).toEqual([]))

const tabs = [
  ['inbox', 'Inbox', 'Входящие', '.nt-notice'],
  ['channels', 'Channels', 'Каналы', '.nt-stats'],
  ['rules', 'Rules', 'Правила', 'article'],
  ['history', 'Delivery history', 'История доставки', '.nt-history tbody tr'],
  ['quiet', 'Quiet hours', 'Тихие часы', '.nt-schedule'],
  ['reports', 'Reports', 'Отчёты', '.nt-reports form'],
] as const
for (const locale of ['en', 'ru']) {
  test('notification views, keyboard and privacy in ' + locale, async ({ page }, info) => {
    test.setTimeout(90000)
    const ru = locale === 'ru'
    if (ru) {
      await page.emulateMedia({ reducedMotion: 'reduce', colorScheme: 'dark' })
      await page.goto('/settings?section=appearance')
      await button(page, 'Light').click()
      await page.getByRole('switch', { name: 'Compact mode' }).click()
      await page.getByRole('switch', { name: 'Privacy mode' }).click()
      await page.locator('.settings-nav').getByText('General').click()
      await page.getByLabel('Language').selectOption('ru')
      await button(page, 'Save changes').click()
      await expect(page.locator('html')).toHaveAttribute('lang', 'ru')
    }
    await page.goto('/notifications')
    const nt = page.locator('main .nt')
    await expect(nt.locator('.nt-notice').first()).toBeVisible()
    await expect(page.locator('html')).toHaveAttribute('data-theme', ru ? 'light' : 'dark')
    await expect(page.locator('html')).toHaveAttribute('data-compact', String(ru))
    await page.evaluate(() => document.fonts.ready)
    for (const [id, en, label, content] of tabs) {
      const tab = button(nt.locator('.tabs'), ru ? label : en)
      await tab.press('Enter')
      await expect(tab).toHaveAttribute('aria-pressed', 'true')
      await expect(nt.locator(content).first()).toBeVisible()
      if (ru) await expect(nt).not.toContainText(/@example|On-call|smtp\.example|ops@/)
      else if (id === 'history') await expect(nt).toContainText('ops@example.org')
      for (const width of [360, 390, 768, 1024, 1440, 1920]) {
        await page.setViewportSize({ width, height: 960 })
        expect(
          await page.evaluate(() => document.documentElement.scrollWidth),
          id + ' ' + width,
        ).toBeLessThanOrEqual(width)
        if (width >= 1024) {
          const rows = await nt
            .locator('.tabs button')
            .evaluateAll(
              (buttons) => new Set(buttons.map((button) => button.getBoundingClientRect().top)).size,
            )
          expect(rows, 'notification tabs should fit on one row').toBe(1)
        }
        await page.screenshot({ path: info.outputPath(id + '-' + width + '.png') })
      }
    }
  })
}

test('email and webhook simulation validates forms, queues a test and confirms deletion', async ({
  page,
}) => {
  await page.setViewportSize({ width: 360, height: 844 })
  await page.goto('/notifications?section=channels')
  const dialog = page.getByRole('dialog')
  const center = page.locator('main .nt')
  for (const kind of ['Email', 'Webhook']) {
    const name = 'QA ' + kind
    await button(center, kind).press('Enter')
    await expect(dialog.getByText(/Simulation only/)).toBeVisible()
    await expect(dialog.locator('input[type=password]')).toHaveCount(0)
    await dialog.getByLabel('Name', { exact: true }).fill(name)
    if (kind === 'Email') {
      await dialog.getByLabel('SMTP host').fill('mail.example.org')
      await dialog.getByLabel('SMTP port').fill('465')
      await dialog.getByLabel('Encryption').selectOption('tls')
      await dialog.getByLabel('Username').fill('qa')
      await dialog.getByLabel('Sender address').fill('qa@example.org')
      const recipients = dialog.getByLabel('Recipients separated by commas')
      await recipients.fill('invalid')
      await button(dialog, 'Save changes').click()
      await expect(recipients).toBeFocused()
      await recipients.fill('qa@example.org,demo@example.org,qa@example.org')
    }
    await dialog.getByRole('checkbox', { name: 'Critical' }).check()
    await button(dialog, 'Save changes').click()
    const card = center.locator('article').filter({ hasText: name })
    await expect(card.locator('.nt-stats dd').nth(1)).toHaveText(kind === 'Email' ? '2' : '1')
    await button(card, 'Simulate delivery').press('Enter')
    await expect(dialog.getByText('Demo only. No messages are sent.')).toBeVisible()
    await page.keyboard.press('Escape')
    await button(center.locator('.tabs'), 'Delivery history').click()
    await center.getByLabel('Channel', { exact: true }).selectOption({ label: name })
    await expect(center.locator('tbody tr')).toHaveCount(kind === 'Email' ? 2 : 1)
    await expect(center.locator('tbody')).toContainText('Test notification')
    await button(center.locator('.tabs'), 'Channels').click()
    await button(card, 'Delete channel').click()
    await button(dialog, 'Cancel').click()
    await expect(card).toBeVisible()
    await button(card, 'Delete channel').click()
    await button(dialog, 'Delete').click()
    await expect(card).toHaveCount(0)
  }
})

test('overview saves optional blocks and opens recent incidents', async ({ page }, info) => {
  await page.goto('/')
  const chart = page.locator('.response-widget')
  const customize = button(page, 'Customize overview')
  const toggleResponseChart = async () => {
    await customize.press('Enter')
    await page.getByRole('menuitem', { name: 'Response time' }).press('Enter')
    // Focus returns to the menu trigger and can scroll a lazy chart out of view.
    await expect(customize).toBeFocused()
  }
  const expectResponseChart = async () => {
    await expect(chart.locator('.metric-stats')).toContainText('Min')
    await chart.locator('.metric-chart .plot').scrollIntoViewIfNeeded()
    await expect(chart.locator('.metric-chart')).toBeInViewport()
    await expect(chart.locator('canvas').first()).toBeVisible()
  }
  await chart.getByLabel('Monitor', { exact: true }).selectOption('gateway')
  await expectResponseChart()
  await toggleResponseChart()
  await expect(chart).toHaveCount(0)
  await page.reload()
  const recent = page.locator('.recent-incidents')
  await expect(recent).toBeVisible()
  await expect(chart).toHaveCount(0)
  await toggleResponseChart()
  await expectResponseChart()
  await recent.locator('.setting-row').first().press('Enter')
  await expect(page.getByRole('dialog').locator('.incident-log')).toBeVisible()
  await page.screenshot({ path: info.outputPath('incident-timeline.png') })
})

test('mobile monitor wizard validates HTTP codes, switches check types and edits DNS', async ({
  page,
}, info) => {
  test.setTimeout(60000)
  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto('/monitors')
  await button(page, 'Create monitor').click()
  const dialog = page.getByRole('dialog')
  const type = dialog.getByRole('combobox', { name: 'Type', exact: true })
  const next = button(dialog, 'Continue')
  const back = button(dialog, 'Back')
  const target = dialog.getByLabel('Resource address')
  await dialog.getByLabel('Name', { exact: true }).fill('Probe')
  await type.selectOption('http')
  await target.fill('http://example.org')
  await next.click()
  await expect(dialog.getByLabel('Check interval')).toHaveValue('60')
  await dialog.getByLabel('Method').selectOption('HEAD')
  await expect(dialog.getByLabel('Required response text')).toHaveCount(0)
  await dialog.getByLabel('Allowed HTTP codes').fill('200,999')
  await next.click()
  await expect(dialog.getByRole('alert')).toContainText('100 to 599')
  await back.click()
  for (const kind of ['tcp', 'tls']) {
    await type.selectOption(kind)
    await target.fill('example.org')
    await dialog.getByLabel('Port', { exact: true }).fill('443')
    await next.click()
    await expect(dialog.getByLabel('Timeout (ms)')).toHaveValue('5000')
    if (kind === 'tls')
      await expect(dialog.getByLabel('Certificate warnings (days)')).toHaveValue('30, 14, 7, 3, 1')
    await back.click()
  }
  await type.selectOption('dns')
  await target.fill('example.org')
  await next.click()
  const records = dialog.getByLabel('Record type')
  await expect(records.locator('option')).toHaveText(['A', 'AAAA', 'CNAME', 'MX', 'TXT', 'NS'])
  await records.selectOption('AAAA')
  const expected = dialog.getByLabel('Expected records, separated by commas')
  await expected.fill('2001:db8::1')
  await page.screenshot({ path: info.outputPath('monitor-editor.png') })
  await next.click()
  await dialog.getByLabel('Notification rule').selectOption('production')
  await dialog.getByRole('switch', { name: 'Maintenance mode' }).press('Space')
  await button(dialog, 'Create monitor').click()
  await expect(page.locator('.monitoring .badge').first()).toHaveText('Maintenance')
  await button(page, 'Actions Probe').click()
  await page.getByRole('menuitem', { name: 'End manual maintenance' }).click()
  await expect(page.locator('.monitoring .badge').first()).toHaveText('Insufficient data')
  await button(page.locator('.monitoring .tabs'), 'Settings').click()
  await button(page, 'Edit monitor').click()
  await expect(type).toBeDisabled()
  await expect(target).toHaveValue('example.org')
  await next.click()
  await expect(records).toHaveValue('AAAA')
  await expect(expected).toHaveValue('2001:db8::1')
  await next.click()
  await expect(dialog.getByLabel('Notification rule')).toHaveValue('production')
  await page.keyboard.press('Escape')
  await expect(dialog).toHaveCount(0)
})
