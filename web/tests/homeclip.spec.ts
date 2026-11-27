import { createHash, randomUUID } from 'node:crypto'
import { readFile } from 'node:fs/promises'
import { expect, test, type Page } from '@playwright/test'
import jsQR from 'jsqr'
import type { Page as MessagePage } from '../src/api'

const sha256 = (data: Buffer) => createHash('sha256').update(data).digest('hex')
const send = (page: Page) => page.getByRole('button', { name: '发送', exact: true })
const draft = (page: Page) => page.getByRole('textbox', { name: '消息内容', exact: true })

test.beforeEach(async ({ page, request }) => {
  page.on('dialog', dialog => dialog.accept())
  for (;;) {
    const { messages } = await (await request.get('/api/messages')).json() as MessagePage
    if (!messages.length) break
    for (const message of messages) await request.delete(`/api/messages/${message.id}`)
  }
})

test('text syncs between pages with replies, edits, deletes and a QR code', async ({ page, context }) => {
  const peer = await context.newPage()
  peer.on('dialog', dialog => dialog.accept())
  await page.goto('/')
  await peer.goto('/')
  await expect(page.getByRole('status')).toHaveText('已连接')
  const text = '回家路上，记得带牛奶。\n https://example.com/家庭?a=1&b=2 '
  await draft(page).fill(text)
  await send(page).click()
  await expect(peer.locator('.text')).toHaveText(text)

  await page.getByRole('button', { name: '二维码' }).click()
  const qr = page.getByRole('img', { name: '包含消息原文的二维码' })
  await expect(qr).toBeVisible()
  const pixels = await qr.evaluate(element => {
    const image = element as HTMLImageElement
    const canvas = document.createElement('canvas')
    canvas.width = image.naturalWidth; canvas.height = image.naturalHeight
    const context = canvas.getContext('2d')!
    context.drawImage(image, 0, 0)
    return { width: canvas.width, height: canvas.height, data: Array.from(context.getImageData(0, 0, canvas.width, canvas.height).data) }
  })
  expect(jsQR(new Uint8ClampedArray(pixels.data), pixels.width, pixels.height)?.data).toBe(text)
  await page.getByRole('button', { name: '关闭二维码' }).click()

  await peer.getByRole('button', { name: '回复' }).click()
  await draft(peer).fill('收到，顺便带面包。')
  await send(peer).click()
  await expect(page.locator('.card')).toHaveCount(2)
  await expect(page.locator('.quote')).toContainText('回家路上')

  const parentId = await page.locator('.card').filter({ hasText: '回家路上' }).last().getAttribute('data-message-id')
  const parent = page.locator(`[data-message-id="${parentId}"]`)
  await parent.getByRole('button', { name: '编辑' }).click()
  await parent.getByRole('textbox', { name: '编辑消息' }).fill('清单已更新：牛奶、面包。')
  await parent.getByRole('button', { name: '保存' }).click()
  await expect(peer.locator('.quote')).toContainText('清单已更新')
  await parent.getByRole('button', { name: '删除' }).click()
  await expect(peer.locator('.card')).toHaveCount(1)
  await expect(peer.locator('.quote')).toHaveCount(0)

  await draft(page).fill('长'.repeat(3000))
  await send(page).click()
  await expect(page.locator('.card')).toHaveCount(2)
  await page.locator('.card').first().getByRole('button', { name: '二维码' }).click()
  await expect(page.getByRole('alert')).toContainText('超过单个二维码的容量')
})

test('a multi-chunk file uploads concurrently, survives a lost response and downloads intact', async ({ page }, testInfo) => {
  test.setTimeout(90_000)
  const chunk = 8 * 1024 * 1024
  const buffer = Buffer.alloc(3 * chunk + 123, 'a')
  buffer.write(`家庭原始文件 ${randomUUID()}\n`)
  let release = () => {}
  const allStarted = new Promise<void>(resolve => { release = resolve })
  let started = 0
  let active = 0
  let peak = 0
  let lostAck = false
  await page.route('**/api/uploads/*/chunks/*', async route => {
    peak = Math.max(peak, ++active)
    if (++started === 4) release()
    try {
      await allStarted
      const response = await route.fetch()
      if (!lostAck && route.request().url().endsWith(`/chunks/${chunk}`)) {
        lostAck = true
        await route.abort('failed')
      } else await route.fulfill({ response })
    } finally { active-- }
  })
  await page.goto('/')
  await page.getByLabel('选择文件').setInputFiles({ name: '家庭记录.txt', mimeType: 'text/plain', buffer })
  await expect(send(page)).toBeEnabled({ timeout: 60_000 })
  expect(lostAck).toBe(true)
  expect(peak).toBe(4)
  await send(page).click()

  const range = page.waitForResponse(response => response.url().includes('/content') && response.status() === 206)
  await page.getByRole('button', { name: '预览 家庭记录.txt' }).click()
  expect((await range).headers()['content-range']).toBe(`bytes 0-1048575/${buffer.length}`)
  await expect(page.locator('pre')).toContainText('家庭原始文件')
  await expect(page.getByRole('dialog')).toContainText(sha256(buffer))
  await page.getByRole('button', { name: '关闭预览' }).click()

  const download = page.waitForEvent('download')
  await page.getByRole('link', { name: '保存 家庭记录.txt' }).click()
  const saved = testInfo.outputPath('download.txt')
  await (await download).saveAs(saved)
  expect((await download).suggestedFilename()).toBe('家庭记录.txt')
  expect(sha256(await readFile(saved))).toBe(sha256(buffer))
})

test('identical content uploads instantly and corrupted bytes can be retried', async ({ page }) => {
  const original = Buffer.from('相同文件，多条消息共享。\n'.repeat(100))
  let chunks = 0
  let corrupt = true
  await page.route('**/api/uploads/*/chunks/*', async route => {
    chunks++
    if (!corrupt) { await route.continue(); return }
    corrupt = false
    const changed = Buffer.from(route.request().postDataBuffer()!)
    changed[0] = 0
    await route.fulfill({ response: await route.fetch({ postData: changed }) })
  })
  await page.goto('/')
  await page.getByLabel('选择文件').setInputFiles({ name: '原名.txt', mimeType: 'text/plain', buffer: original })
  await expect(page.locator('.uploads')).toContainText('SHA-256 不一致')
  await expect(send(page)).toBeDisabled()
  await page.getByRole('button', { name: '重试 原名.txt' }).click()
  await expect(send(page)).toBeEnabled()
  await send(page).click()
  await expect(page.locator('.card')).toHaveCount(1)

  await page.getByLabel('选择文件').setInputFiles({ name: '副本.txt', mimeType: 'text/plain', buffer: original })
  await expect(page.locator('.uploads')).toContainText('秒传')
  expect(chunks, 'the copy skips the network upload').toBe(2)
  await send(page).click()
  await page.locator('.card').last().getByRole('button', { name: '删除' }).click()
  await expect(page.locator('.card')).toHaveCount(1)
  await page.getByRole('button', { name: '预览 副本.txt' }).click()
  await expect(page.locator('pre')).toContainText('相同文件')
})

test('pasted images keep their bytes and the layout fits the viewport', async ({ page }) => {
  await page.goto('/')
  const png = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aRZkAAAAASUVORK5CYII='
  await draft(page).evaluate((element, content) => {
    const transfer = new DataTransfer()
    transfer.items.add(new File([Uint8Array.from(atob(content), char => char.charCodeAt(0))], '粘贴图片.png', { type: 'image/png' }))
    element.dispatchEvent(new ClipboardEvent('paste', { clipboardData: transfer, bubbles: true, cancelable: true }))
  }, png)
  await expect(send(page)).toBeEnabled()
  await send(page).click()
  await page.getByRole('button', { name: '预览 粘贴图片.png' }).click()
  const image = page.getByRole('img', { name: '粘贴图片.png' })
  await expect(image).toBeVisible()
  expect(await image.evaluate(element => (element as HTMLImageElement).naturalWidth)).toBe(1)
  await page.getByRole('button', { name: '关闭预览' }).click()
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true)
})

test('older messages load on demand, search filters, and reconnect catches up', async ({ page, request, context }) => {
  for (let index = 0; index < 43; index++) {
    await request.post('/api/messages', { data: { client_id: randomUUID(), text: `历史消息 ${index}` } })
  }
  await page.goto('/')
  await expect(page.locator('.card')).toHaveCount(40)
  await page.getByRole('button', { name: '加载更早的消息' }).click()
  await expect(page.locator('.card')).toHaveCount(43)
  await expect(page.getByRole('button', { name: '加载更早的消息' })).toHaveCount(0)
  await page.getByRole('searchbox').fill('历史消息 42')
  await expect(page.locator('.card')).toHaveCount(1)
  await page.getByRole('searchbox').fill('')
  await expect(page.locator('.card')).toHaveCount(40)

  await context.setOffline(true)
  const created = await (await request.post('/api/messages', { data: { client_id: randomUUID(), text: '离线期间的新消息' } })).json() as { id: number }
  await context.setOffline(false)
  await expect(page.locator(`[data-message-id="${created.id}"]`)).toBeVisible({ timeout: 20_000 })
})
