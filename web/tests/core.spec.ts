import { test, expect, type Page, type WebSocketRoute } from '@playwright/test'
import { readFileSync } from 'node:fs'
import { randomBytes } from 'node:crypto'
import { createServer } from 'node:net'
import { once } from 'node:events'

const local = 'http://127.0.0.1:15173'
test('local Core setup, one-time enrollment and server details', async ({ page, request }, info) => {
  test.setTimeout(90000)
  const dir = process.env.ENGICLOUD_TEST_DATA
  if (!dir) throw new Error('Run pnpm test:core with a disposable database')
  const issues: string[] = []
  const updateEndpoint = local + '/api/v1/site-update/apply'
  let expectingPasswordRejection = false
  page.on('pageerror', (error) => issues.push(error.message))
  page.on('console', (message) => {
    // Chromium logs the intentional failed owner confirmation as a resource error.
    if (
      expectingPasswordRejection &&
      message.location().url === updateEndpoint &&
      message.type() === 'error' &&
      /^Failed to load resource: .*\b403\b/.test(message.text())
    ) {
      expectingPasswordRejection = false
      return
    }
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
  const registeredAt = Date.now()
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

  const { id, key } = await enrolled.json()
  const server = local + '/servers/' + id
  const agent = local + '/api/v1/agent/'
  const headers = { 'X-EngiCloud-Agent': key }
  const protocol = await request.get(agent + 'protocol')
  expect(protocol.status()).toBe(200)
  const { version, protocol: revision } = await protocol.json()
  expect(revision).toBe(2)
  await page.setViewportSize({ width: 1440, height: 960 })
  await test.step('Override the legacy disk threshold while retaining other global alerts', async () => {
    await page.goto(server)
    await expect(page.locator('.metadata')).toContainText('Доступно обновление')
    await expect(chart(page, 'Время CPU')).toContainText('Нет данных')
    await tab(page, 'Настройки').click()
    await page.getByText('Изменить глобальные пороги для сервера').click()
    await page.getByRole('switch', { name: 'Диск · Наследовать глобальные настройки' }).click()
    await page.getByLabel('Диск (%)').fill('75')
    await page.getByLabel('Диск · Критическое значение (%)').fill('85')
    await page.getByLabel('Диск · Восстановление (%)').fill('65')
    await save(page)
  })
  // Leave time for two normal five-second measurements after enrollment.
  await expect.poll(() => Date.now() - registeredAt, { timeout: 15000 }).toBeGreaterThan(10000)
  const sampledAt = Date.now()
  const live = {
    ...report,
    protocol: revision,
    sampledAt,
    bootId: 'test-boot',
    system: { ...report.system, agent: version },
    cpu: 14,
    disk: 80,
    uptime: report.uptime + 5000,
    extra: {
      cpuUser: 10,
      cpuSystem: 4,
      cpuIdle: 86,
      load5: 0.24,
      ramFree: 1.28,
      tcpEstablished: 11,
      psiMemory: 24,
      oom: 0,
    },
    drives: [
      {
        name: 'vdb1',
        mount: '/data',
        fs: 'ext4',
        capacity: 20,
        used: 16,
        read: 0,
        write: 0,
        iops: 0,
        inodesTotal: 1000,
        inodesUsed: 970,
        inodesFree: 30,
        ioAvailable: false,
      },
    ],
    interfaces: [
      {
        name: 'ens3',
        ip: report.ip,
        connections: 11,
        errors: 3,
        dropped: 7,
        ifIndex: 2,
        counted: true,
        rx: report.rx,
        tx: report.tx,
        rxBytes: report.rxBytes,
        txBytes: report.txBytes,
      },
    ],
  }
  await test.step('Upgrade to protocol v2 and retry an out-of-order history batch', async () => {
    const sent = await request.post(agent + 'report', { headers, data: live })
    expect(sent.status()).toBe(204)
    const delayed = {
      ...live,
      sampledAt: sampledAt - 5000,
      uptime: live.uptime - 5000,
      cpu: 44,
      disk: 20,
      extra: { ...live.extra, cpuUser: 40, cpuIdle: 56, psiMemory: 2, oom: 3 },
      drives: [{ ...live.drives[0], used: 4, inodesUsed: 100, inodesFree: 900 }],
    }
    const tooOld = await request.post(agent + 'batch', {
      headers,
      data: { samples: [{ ...delayed, sampledAt: registeredAt - 60000 }] },
    })
    expect(tooOld.status()).toBe(400)
    const samples = [
      delayed,
      {
        ...delayed,
        sampledAt: sampledAt - 10000,
        uptime: live.uptime - 10000,
        cpu: 24,
        extra: { ...delayed.extra, cpuUser: 20, cpuIdle: 76, oom: 0 },
      },
    ]
    for (let i = 0; i < 2; i++) {
      const batch = await request.post(agent + 'batch', { headers, data: { samples } })
      expect(batch.status()).toBe(204)
    }
    await page.goto(server)
    await expect(page.locator('.metadata')).toContainText(version)
    await expect(page.locator('.metadata')).not.toContainText('Доступно обновление')
    await expect(page.locator('.detail-stats .value').first()).toHaveText('14%')
    await expect(chart(page, 'Время CPU').locator('tbody tr').first().locator('td')).toHaveText([
      '10',
      '10',
      '23.33',
      '40',
    ])
    await expect(
      chart(page, 'Завершения процессов из-за нехватки памяти (OOM)').locator('tbody td'),
    ).toHaveText(['0', '0', '1', '3'])
    await tab(page, 'Система').click()
    await expect(pair(page, 'Совместимость агента')).toHaveText('Совместим')
    await expect(pair(page, 'Обновление агента')).toHaveText('Актуальная версия')
    await tab(page, 'Сеть').click()
    await expect(page.getByRole('combobox', { name: 'Интерфейс' })).toHaveValue('ens3')
    await expect(chart(page, 'Счётчики пакетов').locator('tbody td:first-of-type')).toHaveText([
      '3',
      '7',
    ])
    await expect(
      chart(page, 'Соединения TCP').locator('tbody tr').nth(1).locator('td').first(),
    ).toHaveText('11')
    await expect(chart(page, 'Состояния TCP')).toContainText('Нет данных')
    await page.screenshot({ path: info.outputPath('network-v2.png') })
  })
  await test.step('Persist a custom monthly quota, direction, reset day and thresholds', async () => {
    await page.getByLabel('Лимит в месяц (ГБ)').fill('125')
    await page.getByLabel('День сброса').selectOption('12')
    await page.getByLabel('Учитывать трафик').selectOption('tx')
    await page.getByLabel('Пороги трафика (%)').fill('50, 75, 99')
    await save(page)
    await page.reload()
    await tab(page, 'Сеть').click()
    await expect(page.getByLabel('Лимит в месяц (ГБ)')).toHaveValue('125')
    await expect(page.getByLabel('День сброса')).toHaveValue('12')
    await expect(page.getByLabel('Учитывать трафик')).toHaveValue('tx')
    await expect(page.getByLabel('Пороги трафика (%)')).toHaveValue('50, 75, 99')
    await expect(page.locator('.traffic')).toContainText('/ 125 GB')
    await tab(page, 'Настройки').click()
    await page.getByText('Изменить глобальные пороги для сервера').click()
    await expect(page.getByLabel('Диск (%)')).toHaveValue('75')
  })
  await test.step('Only current disk, inode and PSI incidents open, with a link to the affected mount', async () => {
    await page.goto(local + '/incidents')
    await page.getByLabel('Статус', { exact: true }).selectOption('active')
    const rows = page.locator('.event-table tbody tr')
    await expect(rows).toHaveCount(3)
    await expect(rows.filter({ hasText: 'Мало места на диске' })).toContainText(
      'Диск заполнен на · /data · 80%',
    )
    await expect(rows.filter({ hasText: 'Высокая нагрузка на ресурсы' })).toContainText(
      'Нехватка памяти · 24%',
    )
    await expect(rows.filter({ hasText: 'Заканчиваются иноды' })).toContainText('/data · 97%')
    await page.getByRole('button', { name: 'Заканчиваются иноды' }).click()
    await expect(pair(page, 'Максимальное значение')).toHaveText('97%')
    const history = page.waitForResponse((response) => {
      const url = new URL(response.url())
      return (
        url.pathname === '/api/v1/history' &&
        url.searchParams.get('id') === id &&
        url.searchParams.get('resource') === 'drive:/data' &&
        url.searchParams.has('end')
      )
    })
    await dialog.getByRole('link', { name: 'Открыть график' }).click()
    expect((await history).status()).toBe(200)
    await expect(page.locator('.incident-chart')).toContainText('Время инцидента')
    await expect(tab(page, 'Хранилище')).toHaveAttribute('aria-pressed', 'true')
    await expect(page.getByRole('combobox', { name: 'Точка монтирования' })).toHaveValue('/data')
    const inode = page.locator('.metric-chart').first()
    await expect(inode).toHaveAttribute('aria-label', 'Использование инодов')
    await expect(inode.locator('canvas')).toBeVisible()
    await expect(inode.locator('tbody td')).toHaveText(['97', '10', '39', '97'])
    await expect(chart(page, 'IOPS')).toContainText('Нет данных')
    await page.screenshot({ path: info.outputPath('incident-v2.png') })
    await page.getByRole('button', { name: 'К текущим данным' }).click()
    await expect(page).toHaveURL(server)
  })
  await test.step('Recover Core diagnostics from a truncated response', async () => {
    const api = local + '/api/v1/diagnostics'
    await page.route(api, (route) => route.fulfill({ contentType: 'application/json', body: '{' }))
    await page.goto(local + '/settings?section=diagnostics')
    await expect(page.locator('.notice')).toContainText('Диагностика недоступна')
    await page.unroute(api)
    await page.getByRole('button', { name: 'Повторить' }).click()
    await expect(pair(page, 'Версия Core')).toHaveText(version)
    await expect(pair(page, 'Зарегистрировано агентов')).toHaveText('1')
    await expect(pair(page, 'Отчёты с момента запуска')).toHaveText('3')
    await expect(pair(page, 'Размер базы')).toContainText('WAL')
    await expect(pair(page, 'База данных')).toHaveText('Подключено')
  })
  await test.step('Configure services on a legacy agent, receive a local heartbeat and schedule maintenance', async () => {
    await page.goto(server)
    await tab(page, 'Службы').click()
    await expect(
      page.getByText('Обновите агент Linux для сбора данных о службах.').first(),
    ).toBeVisible()
    await page.getByRole('button', { name: 'Выбрать службы' }).click()
    await dialog.getByRole('button', { name: 'nginx', exact: true }).click()
    await save(page)
    await expect(page.getByRole('heading', { name: 'nginx.service' })).toBeVisible()
    await page.goto(local + '/monitors')
    await page.getByRole('button', { name: 'Создать монитор' }).click()
    await dialog.getByLabel('Название', { exact: true }).fill('job-local')
    await dialog.getByRole('combobox', { name: 'Тип', exact: true }).selectOption('heartbeat')
    for (let i = 0; i < 2; i++) await dialog.getByRole('button', { name: 'Продолжить' }).click()
    const created = page.waitForResponse(
      (r) => r.request().method() === 'POST' && r.url() === local + '/api/v1/monitors',
    )
    await dialog.getByRole('button', { name: 'Создать монитор' }).click()
    const { secret: oneTime } = await (await created).json()
    await expect(dialog.getByRole('button', { name: 'Копировать секрет' })).toBeVisible()
    expect(/^[0-9a-f]{64}$/.test(oneTime)).toBe(true)
    await dialog.getByRole('button', { name: 'Готово' }).click()
    await expect(page.getByRole('heading', { name: 'job-local' })).toBeVisible()
    const monitorId = new URL(page.url()).pathname.split('/').at(-1)
    const signal = await request.post(local + '/api/v1/heartbeats/' + monitorId, {
      headers: { Authorization: 'Bearer ' + oneTime },
    })
    expect(signal.status()).toBe(204)
    await expect(page.locator('.monitoring .title-row .badge').first()).toContainText('Доступно')
    expect(
      (
        await page.evaluate(() => JSON.stringify([localStorage, sessionStorage, location.href]))
      ).includes(oneTime),
    ).toBe(false)
    await page.goto(local + '/maintenance')
    await page.getByRole('button', { name: 'Запланировать обслуживание' }).click()
    await dialog.getByLabel('Название', { exact: true }).fill('Window')
    await dialog
      .getByRole('combobox', { name: 'Мониторы', exact: true })
      .selectOption({ label: 'job-local' })
    await dialog.getByRole('button', { name: 'Создать', exact: true }).click()
    await expect(page.locator('article').filter({ hasText: 'Window' }).locator('.badge')).toBeVisible()
    await page.goto(local + '/monitors')
    await expect(
      page.locator('.monitor-table tbody tr').filter({ hasText: 'job-local' }).locator('.badge'),
    ).toContainText('Обслуживание')
    await page.screenshot({ path: info.outputPath('monitors-core.png') })
  })
  await test.step('Create, edit and remove a disabled webhook without exposing its secret', async () => {
    const secret = randomBytes(24).toString('hex')
    const destination = 'https://alerts.example.test/disabled'
    const channels = local + '/api/v1/notifications/channels'
    const owner = dialog.locator('[name=currentPassword]')
    const name = dialog.getByLabel('Название', { exact: true })
    const enabled = dialog.getByRole('switch', { name: 'Включено' })
    const card = page.locator('main article').filter({ hasText: 'QA webhook' })
    const send = card.getByRole('button', { name: 'Тестовое уведомление' })
    await page.goto(local + '/notifications?section=channels')
    await page.getByRole('button', { name: 'Вебхук', exact: true }).click()
    await enabled.click()
    await expect(enabled).toHaveAttribute('aria-checked', 'false')
    await name.fill('QA webhook')
    await dialog.locator('[name=url]').fill(destination)
    await dialog.locator('[name=secret]').fill(secret)
    await owner.fill(replacement)
    await save(page)
    await expect(send).toBeDisabled()
    const reload = page.waitForResponse((r) => r.request().method() === 'GET' && r.url() === channels)
    await page.reload()
    const result = await (await reload).text()
    await expect(card).toContainText('••••••••')
    await expect(send).toBeDisabled()
    const visible = await page.evaluate(() =>
      JSON.stringify([localStorage, sessionStorage, location.href, document.body.innerText]),
    )
    expect([secret, destination, replacement].some((s) => (result + visible).includes(s))).toBe(false)
    await card.getByRole('button', { name: 'Настройки' }).click()
    await expect(enabled).toHaveAttribute('aria-checked', 'false')
    for (const field of ['url', 'secret'])
      expect((await dialog.locator('[name=' + field + ']').inputValue()) === '').toBe(true)
    await name.fill('QA webhook revised')
    await owner.fill(replacement)
    await save(page)
    await expect(card).toContainText('QA webhook revised')
    await expect(send).toBeDisabled()
    await card.getByRole('button', { name: 'Удалить канал' }).click()
    await owner.fill(replacement)
    await dialog.getByRole('button', { name: 'Удалить', exact: true }).click()
    await expect(card).toHaveCount(0)
  })
  await test.step('Approve an exact site build through Core and a disposable socket', async () => {
    await page.goto(local + '/settings?section=about')
    const check = page.getByRole('button', { name: 'Проверить обновления' })
    await check.click()
    await expect(page.getByText('Служба обновления сайта не настроена.')).toBeVisible()
    const current = 'a'.repeat(40)
    const revision = 'b'.repeat(40)
    const site = 'c'.repeat(40)
    const actions: string[] = []
    const service = createServer({ allowHalfOpen: true }, (socket) => {
      let line = ''
      socket.setEncoding('utf8').on('data', (part) => (line += part))
      socket.on('end', () => {
        const body = JSON.parse(line)
        const checking = body.action === 'check'
        const valid = checking
          ? Object.keys(body).length === 1
          : body.action === 'apply' &&
            Object.keys(body).length === 4 &&
            body.current === current &&
            body.revision === revision &&
            body.site === site
        actions.push(valid ? body.action : 'unexpected')
        const reply = checking
          ? { status: 'available', current, revision, site }
          : { status: 'updated', current: revision, revision, site }
        socket.end(JSON.stringify(reply) + '\n')
      })
    })
    service.listen(dir + '/site-update.sock')
    await once(service, 'listening')
    try {
      await check.click()
      await page.getByRole('button', { name: 'Обновить из GitHub' }).click()
      const pass = dialog.locator('[name=currentPassword]')
      const submit = dialog.getByRole('button', { name: 'Подтвердить обновление' })
      await expect(dialog.getByText(revision, { exact: true })).toBeVisible()
      await page.screenshot({ path: info.outputPath('site-owner.png') })
      await pass.fill(password)
      expectingPasswordRejection = true
      const denial = page.waitForResponse(updateEndpoint)
      await submit.click()
      expect((await denial).status()).toBe(403)
      await expect(dialog.getByRole('alert')).toContainText('Проверьте текущий пароль владельца.')
      expectingPasswordRejection = false
      await expect(pass).toHaveValue('')
      expect(actions).toEqual(['check'])
      const rejected = Date.now()
      await expect.poll(() => Date.now() - rejected).toBeGreaterThan(1500)
      await pass.fill(replacement)
      await submit.click()
      await expect(page.getByRole('button', { name: 'Перезагрузить страницу' })).toBeVisible()
      expect(actions).toEqual(['check', 'apply'])
      const stored = await page.evaluate(() =>
        JSON.stringify([localStorage, sessionStorage, location.href]),
      )
      expect([password, replacement].some((value) => stored.includes(value))).toBe(false)
    } finally {
      service.close()
    }
  })
  await test.step('Keep the last good readings until both WebSocket and REST recover', async () => {
    await connectionRecovery(page, server)
  })
  expect(issues).toEqual([])
})

const chart = (page: Page, name: string) => page.getByRole('region', { name, exact: true })
const tab = (page: Page, name: string) =>
  page.locator('.tabs').getByRole('button', { name, exact: true })
const pair = (page: Page, name: string) =>
  page
    .locator('.pairs > div')
    .filter({ has: page.getByText(name, { exact: true }) })
    .locator('dd')
async function save(page: Page) {
  await page.getByRole('button', { name: 'Сохранить', exact: true }).click()
  await expect(page.getByText('Изменения сохранены')).toBeVisible()
}

async function connectionRecovery(page: Page, server: string) {
  await page.clock.install()
  let socket: WebSocketRoute | undefined
  let blocked = false
  await page.routeWebSocket('**/api/v1/live', (ws) => {
    if (blocked) ws.onMessage(() => ws.close())
    else {
      socket = ws
      ws.connectToServer()
    }
  })
  await page.goto(server)
  const connection = page.locator('.core-state')
  const data = page.locator('.detail-stats .value').first()
  await expect(connection).toHaveText('Подключено')
  await expect(data).toHaveText('14%')
  blocked = true
  await socket!.close()
  await expect(connection).toHaveText('Восстановление связи')
  const api = local + '/api/v1/state'
  const polled = page.waitForResponse(api)
  await page.clock.fastForward(7000)
  expect((await polled).status()).toBe(200)
  await page.route(api, (route) => route.fulfill({ contentType: 'application/json', body: '{' }))
  await page.clock.fastForward(7000)
  await expect(connection).toHaveText('Данные устарели')
  await expect(data).toHaveText('14%')
  await page.clock.fastForward(31000)
  await expect(connection).toHaveText('Связь потеряна')
  await expect(page.locator('main [role=status]')).toContainText(
    'Показаны данные последнего успешного ответа Core.',
  )
  await expect(data).toHaveText('14%')
  await page.unroute(api)
  blocked = false
  await page.clock.fastForward(31000)
  await expect(connection).toHaveText('Подключено')
  await expect(page.locator('main .notice.warning')).toHaveCount(0)
  await expect(data).toHaveText('14%')
}
