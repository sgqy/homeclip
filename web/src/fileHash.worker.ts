import { createSHA256 } from 'hash-wasm'
import type { HashMessage } from './fileHash'

const send = (message: HashMessage) => self.postMessage(message)

self.onmessage = async ({ data: file }: MessageEvent<File>) => {
  try {
    const hasher = (await createSHA256()).init()
    const step = 8 * 1024 * 1024
    for (let offset = 0; offset < file.size; offset += step) {
      const end = Math.min(offset + step, file.size)
      hasher.update(new Uint8Array(await file.slice(offset, end).arrayBuffer()))
      send({ kind: 'progress', processed: end })
    }
    send({ kind: 'done', sha256: hasher.digest('hex') })
  } catch (error) {
    send({ kind: 'error', message: error instanceof Error ? error.message : '文件摘要计算失败' })
  }
}
