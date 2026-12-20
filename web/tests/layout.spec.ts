import { expect, test } from '@playwright/test'
for (const width of [1440, 1280, 390, 360, 768, 1024, 1920]) {
  test('Overview at ' + width, async ({ page }, info) => {
    const errors: string[] = []
    page.on('pageerror', (error) => errors.push(error.message))
    page.on('console', (msg) => {
      if (msg.type() === 'error' || msg.type() === 'warning') errors.push(msg.text())
    })
    await page.setViewportSize({ width, height: width > 1500 ? 1080 : 960 })
    await page.goto('/')
    await expect(page.getByText('DE-01').first()).toBeVisible({ timeout: 8000 })
    await expect(page.locator('canvas').first()).toBeVisible()
    await page.evaluate(() => document.fonts.ready)
    await page.waitForTimeout(550)
    await page.screenshot({ path: info.outputPath('overview.png') })
    expect(errors).toEqual([])
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width)
    expect(
      await page
        .locator('.table-shell')
        .evaluateAll((tables) => tables.every((t) => t.scrollWidth <= t.clientWidth + 1)),
    ).toBeTruthy()
  })
}
