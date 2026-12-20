import { test, expect } from '@playwright/test'

for (const width of [1440, 768, 360]) {
  test('manual offline site update at ' + width, async ({ page }, info) => {
    const ru = width === 360
    const issues: string[] = []
    page.on('pageerror', (err) => issues.push(err.message))
    page.on('console', (msg) => {
      if (['error', 'warning'].includes(msg.type())) issues.push(msg.text())
    })
    await page.route(/github\.com|\/api\/v1\/site-update\//, (route) => {
      issues.push('Unexpected network request in the demo')
      return route.abort()
    })
    await page.setViewportSize({ width, height: 960 })
    const button = (name: string) => page.getByRole('button', { name, exact: true })
    if (width <= 768) {
      await page.emulateMedia({ reducedMotion: 'reduce', colorScheme: 'light' })
      await page.goto('/settings?section=appearance')
      await button(ru ? 'System' : 'Light').click()
      await page.getByRole('switch', { name: 'Privacy mode' }).click()
      if (ru) {
        await page.getByRole('switch', { name: 'Compact mode' }).click()
        await button('General').click()
        await page.getByLabel('Language').selectOption('ru')
        await button('Save changes').click()
        await expect(page.locator('html')).toHaveAttribute('lang', 'ru')
      }
    }
    await page.goto('/settings?section=about')
    const check = button(ru ? 'Проверить обновления' : 'Check for updates')
    const update = button(ru ? 'Обновить из GitHub' : 'Update from GitHub')
    await expect(check).toBeVisible()
    await expect(update).toHaveCount(0)
    await expect(page.locator('html')).toHaveAttribute('data-theme', width === 1440 ? 'dark' : 'light')
    await check.press('Enter')
    await expect(update).toBeVisible()
    await page.evaluate(() => document.fonts.ready)
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(width)
    await page.screenshot({ path: info.outputPath('site-update.png'), fullPage: true })

    const dialog = page.getByRole('dialog')
    await update.press('Enter')
    await expect(dialog.getByText(ru ? /Деморежим/ : /Demo only/)).toBeVisible()
    await expect(dialog.locator('input')).toHaveCount(0)
    await expect(dialog.getByText(/^[a-f0-9]{40}$/)).toHaveCount(3)
    expect(await dialog.evaluate((node) => node.scrollWidth <= node.clientWidth)).toBe(true)
    await page.screenshot({ path: info.outputPath('site-confirm.png') })
    await page.keyboard.press('Escape')
    await expect(dialog).toHaveCount(0)
    await update.click()
    await button(ru ? 'Подтвердить обновление' : 'Confirm update').click()
    await expect(
      page.getByText(ru ? 'Обновление сайта смоделировано.' : 'Site update simulated.'),
    ).toBeVisible()
    await expect(update).toHaveCount(0)
    await check.click()
    await expect(
      page.getByText(ru ? 'Установлена последняя версия сайта.' : 'The site is up to date.'),
    ).toBeVisible()
    expect(issues).toEqual([])
  })
}
