export type HashMessage =
  | { kind: 'progress'; processed: number }
  | { kind: 'done'; sha256: string }
  | { kind: 'error'; message: string }

/** SHA-256 of a file, computed in a worker (crypto.subtle is unavailable over LAN HTTP). */
export function hashFile(file: File, signal: AbortSignal, onProgress: (processed: number) => void): Promise<string> {
  return new Promise((resolve, reject) => {
    signal.throwIfAborted()
    const worker = new Worker(new URL('./fileHash.worker.ts', import.meta.url), { type: 'module' })
    function finish() { signal.removeEventListener('abort', cancel); worker.terminate() }
    function cancel() { finish(); reject(signal.reason) }
    worker.onmessage = ({ data }: MessageEvent<HashMessage>) => {
      if (data.kind === 'progress') { onProgress(data.processed); return }
      finish()
      if (data.kind === 'done') resolve(data.sha256)
      else reject(new Error(data.message))
    }
    worker.onerror = () => { finish(); reject(new Error('文件摘要计算失败，请重试')) }
    signal.addEventListener('abort', cancel, { once: true })
    worker.postMessage(file)
  })
}
