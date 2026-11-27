import { computed, markRaw, onBeforeUnmount, ref } from 'vue'
import { ApiError, api, errorText, request, uniqueId, type Attachment, type Upload } from './api'
import { hashFile } from './fileHash'

/** Must match `CHUNK_SIZE` in `src/files.rs`. */
const CHUNK_SIZE = 8 * 1024 * 1024
/** Chunks in flight per file; leaves browser connections free for SSE and the API. */
const CONCURRENCY = 4

type UploadStatus =
  | { kind: 'queued' | 'uploading' | 'verifying' }
  | { kind: 'hashing'; processed: number }
  | { kind: 'error'; message: string }
  | { kind: 'ready'; attachment: Attachment; reused: boolean }

export interface UploadTask {
  key: string
  file: File
  serverId: string | null
  sha256: string | null
  uploaded: number
  status: UploadStatus
}

function sleep(ms: number, signal: AbortSignal) {
  return new Promise<void>((resolve, reject) => {
    const timer = setTimeout(resolve, ms)
    signal.addEventListener('abort', () => { clearTimeout(timer); reject(signal.reason) }, { once: true })
  })
}

/** Attachment queue for the composer. Files upload one at a time, each in parallel chunks. */
export function useUploads() {
  const tasks = ref<UploadTask[]>([])
  let running: { key: string; controller: AbortController } | undefined
  const ready = computed(() => tasks.value.every(task => task.status.kind === 'ready'))
  const attachments = computed(() => tasks.value.flatMap(task => task.status.kind === 'ready' ? [task.status.attachment] : []))

  function accept(task: UploadTask, upload: Upload, reused: boolean) {
    const { sha256 } = upload
    if (sha256 === null || sha256 !== task.sha256) throw new Error('服务器 SHA-256 与本地文件不一致，请重新选择文件')
    task.status = { kind: 'ready', attachment: { ...upload, sha256 }, reused }
  }

  async function sendChunks(task: UploadTask, path: string, from: number, signal: AbortSignal) {
    let next = from
    let failed = false
    async function worker() {
      while (next < task.file.size && !failed) {
        const offset = next
        next = Math.min(offset + CHUNK_SIZE, task.file.size)
        try {
          const progress = await api<Upload>(`${path}/chunks/${offset}`, {
            method: 'PUT', body: task.file.slice(offset, next), signal,
          })
          task.uploaded = Math.max(task.uploaded, progress.uploaded)
        } catch (cause) { failed = true; throw cause }
      }
    }
    // Wait for every in-flight chunk before the caller re-queries progress.
    const results = await Promise.allSettled(Array.from({ length: CONCURRENCY }, worker))
    const failure = results.find(result => result.status === 'rejected')
    if (failure) throw failure.reason
  }

  async function run(task: UploadTask, signal: AbortSignal) {
    task.sha256 ??= await hashFile(task.file, signal, processed => { task.status = { kind: 'hashing', processed } })
    task.status = { kind: 'uploading' }
    if (!task.serverId) {
      const upload = await api<Upload>('/uploads', {
        method: 'POST', body: JSON.stringify({ name: task.file.name, size: task.file.size, sha256: task.sha256 }), signal,
      })
      task.serverId = upload.id
      if (upload.sha256 !== null) { task.uploaded = upload.size; accept(task, upload, true); return }
    }
    const path = `/uploads/${task.serverId}`
    for (let attempt = 1; ; attempt++) {
      try {
        const progress = await api<Upload>(path, { signal })
        task.uploaded = progress.uploaded
        if (progress.sha256 === null) {
          await sendChunks(task, path, progress.received, signal)
          task.status = { kind: 'verifying' }
          accept(task, await api<Upload>(`${path}/complete`, { method: 'POST', signal }), false)
        } else accept(task, progress, false)
        return
      } catch (cause) {
        // Retry network and server errors; client errors (except races) are final.
        const final = cause instanceof ApiError && cause.status < 500 && cause.status !== 409
        if (signal.aborted || final || attempt > 3) throw cause
        await sleep(700 * 2 ** attempt, signal)
        task.status = { kind: 'uploading' }
      }
    }
  }

  function pump() {
    if (running) return
    const task = tasks.value.find(task => task.status.kind === 'queued')
    if (!task) return
    const controller = new AbortController()
    running = { key: task.key, controller }
    run(task, controller.signal)
      .catch((cause: unknown) => {
        if (!controller.signal.aborted) task.status = { kind: 'error', message: errorText(cause) }
      })
      .finally(() => { running = undefined; pump() })
  }

  function add(files: File[]) {
    tasks.value.push(...files.map(file => ({
      key: uniqueId(), file: markRaw(file), serverId: null, sha256: null, uploaded: 0, status: { kind: 'queued' } as const,
    })))
    pump()
  }
  function retry(task: UploadTask) { task.status = { kind: 'queued' }; pump() }
  async function remove(task: UploadTask) {
    if (running?.key === task.key) running.controller.abort()
    tasks.value = tasks.value.filter(item => item.key !== task.key)
    if (task.serverId) await request(`/uploads/${task.serverId}`, { method: 'DELETE' })
  }
  function clear() { tasks.value = [] }
  onBeforeUnmount(() => running?.controller.abort())
  return { tasks, ready, attachments, add, retry, remove, clear }
}
