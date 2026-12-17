import { test, expect } from '@playwright/test'

test('dashboard and detail links stay inside the deployment path after reload', async ({
  page,
  baseURL,
}) => {
  const entry = new URL(process.env.ENGICLOUD_URL ?? '/', baseURL)
  const prefix = entry.pathname.replace(/\/$/, '')
  const errors: string[] = []
  page.on('pageerror', (error) => errors.push(error.message))
  page.on('console', (message) => {
    if (message.type() === 'error') errors.push(message.text())
  })
  page.on('response', (response) => {
    if (response.status() >= 400) errors.push(response.status() + ' ' + response.url())
  })
  const response = await page.goto(entry.href)
  expect(response?.ok()).toBeTruthy()
  if (process.env.ENGICLOUD_URL) {
    await expect(page).toHaveURL(entry.origin + prefix + '/login')
    await expect(page.locator('input[type=email]')).toBeVisible()
    await expect(page.locator('[name=password]')).toBeVisible()
    expect((await page.request.get(entry.origin + prefix + '/api/v1/state')).status()).toBe(401)
    await page.goto(entry.origin + prefix + '/servers/protected')
    await expect(page).toHaveURL(entry.origin + prefix + '/login')
    expect(errors).toEqual([])
    return
  }
  await expect(page.getByRole('heading', { name: 'Overview', exact: true })).toBeVisible()
  await expect(page.locator('canvas').first()).toBeVisible()
  await page.getByRole('link', { name: 'DE-01', exact: true }).click()
  await expect(page).toHaveURL(entry.origin + prefix + '/servers/de-01')
  const reload = await page.reload()
  expect(reload?.ok()).toBeTruthy()
  await expect(page.getByRole('heading', { name: 'DE-01' })).toBeVisible()
  await page.getByRole('button', { name: 'Network', exact: true }).click()
  await expect(page.getByText('Network interfaces')).toBeVisible()
  await expect(page.getByRole('link', { name: 'Overview', exact: true })).toHaveAttribute(
    'href',
    prefix + '/',
  )
  expect(
    await page
      .locator('img.flag')
      .first()
      .evaluate((flag: HTMLImageElement) => flag.naturalWidth),
  ).toBeGreaterThan(0)
  expect(errors).toEqual([])
})
