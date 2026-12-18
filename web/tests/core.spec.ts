import { test, expect } from '@playwright/test'
import { readFileSync } from 'node:fs'
import { randomBytes } from 'node:crypto'

const local = 'http://127.0.0.1:15173'
test('local Core setup, one-time enrollment and server details', async ({ page, request }, info) => {
  test.setTimeout(90000)
  const dir = process.env.ENGICLOUD_TEST_DATA
  if (!dir) throw new Error('Run pnpm test:core with a disposable database')
  const issues: string[] = []
  page.on('pageerror', (error) => issues.push(error.message))
  page.on('console', (message) => {
    if (['warning', 'error'].includes(message.type())) issues.push(message.text())
  })
  const code = readFileSync(dir + '/setup-code', 'utf8').trim()
  await page.goto(local)
  await expect(page.locator('[name=code]')).toBeVisible()
  await page.screenshot({ path: info.outputPath('setup.png') })
  await page.locator('[name=code]').fill(code)
  await page.locator('[name=email]').fill('admin@example.org')
  const password = randomBytes(24).toString('hex')
  await page.locator('[name=password]').fill(password)
  await page.locator('[type=submit]').click()
  await page.getByRole('button', { name: 'Добавить сервер', exact: true }).first().click()
  const dialog = page.getByRole('dialog')
  await dialog.getByRole('textbox', { name: 'Название', exact: true }).fill('test-linux')
  await dialog.getByRole('button', { name: 'Настроить по SSH' }).click()
  await expect(dialog.getByRole('alert')).toContainText('Исполнитель SSH недоступен')
  await expect(dialog.getByRole('button', { name: 'Продолжить' })).toBeDisabled()
  await expect(dialog.locator('input[type=password], input[type=file]')).toHaveCount(0)
  await dialog.getByRole('button', { name: 'Назад' }).click()
  await expect(dialog.getByRole('textbox', { name: 'Название', exact: true })).toHaveValue('test-linux')
  await dialog.getByRole('textbox', { name: 'Город', exact: true }).fill('Moscow')
  await dialog.getByRole('button', { name: 'Продолжить' }).click()
  const command = await dialog.locator('code').innerText()
  const token = command.match(/[a-f0-9]{64}/)?.[0]
  expect(!!token).toBe(true)
  const report = {
    os: 'Ubuntu',
    arch: 'x86_64',
    model: 'Virtual CPU',
    cores: 2,
    frequency: 2.4,
    ram: 4.05,
    capacity: 20,
    ip: '192.0.2.1',
    uptime: 657300000,
    cpu: 10.8,
    memory: 45,
    disk: 21,
    load: 0.1,
    swap: 0,
    read: 0,
    write: 0,
    rx: 0.25,
    tx: 0.01,
    rxBytes: 1,
    txBytes: 2,
    interfaces: [],
    drives: [],
    system: {
      hostname: 'test-linux',
      kernel: '6',
      virtualization: 'KVM',
      swap: 0,
      agent: '0.2.0',
      zone: 'UTC',
    },
  }
  const enroll = () =>
    request.post(local + '/api/v1/agent/enroll', {
      headers: { 'X-EngiCloud-Agent': token! },
      data: report,
    })
  const enrolled = await enroll()
  expect(enrolled.status()).toBe(200)
  expect((await enroll()).status()).toBe(401)
  await expect(dialog.locator('.success')).toBeVisible({ timeout: 12000 })
  await dialog.getByRole('button', { name: 'Готово' }).click()
  await page.getByRole('link', { name: 'test-linux', exact: true }).click()
  await page.reload()
  await expect(page.getByRole('heading', { name: 'test-linux' })).toBeVisible()
  await expect(page.locator('canvas').first()).toBeVisible()
  for (const width of [1440, 768, 360]) {
    await page.setViewportSize({ width, height: 900 })
    await page.screenshot({ path: info.outputPath('detail-' + width + '.png') })
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBeTruthy()
  }
  await page.getByRole('button', { name: 'Сеть', exact: true }).click()
  await expect(page.getByText('Сетевые интерфейсы')).toBeVisible()
  await page.getByRole('button', { name: 'Система', exact: true }).click()
  await expect(page.getByText('0.2.0', { exact: true })).toBeVisible()
  await page.goto(local + '/settings?section=account')
  const replacement = randomBytes(24).toString('hex')
  await page.locator('input[name=current]').fill(password)
  await page.locator('input[name=first]').fill(replacement)
  await page.locator('input[name=second]').fill(replacement)
  await page.getByRole('button', { name: 'Сменить пароль', exact: true }).click()
  await expect(page.getByText('Пароль изменён')).toBeVisible()
  const storage = await page.evaluate(() =>
    JSON.stringify([localStorage, sessionStorage, location.href]),
  )
  expect([password, replacement, token!, code].some((value) => storage.includes(value))).toBe(false)
  expect(issues).toEqual([])
})
