<script setup lang="ts">
import { computed, shallowRef, useTemplateRef, watch } from 'vue'
import { Paperclip, RotateCcw, X } from '@lucide/vue'
import { api, errorText, uniqueId, type Message } from '../api'
import { formatSize } from '../format'
import { useUploads, type UploadTask } from '../useUploads'

const { reply } = defineProps<{ reply: Message | null }>()
const emit = defineEmits<{ sent: [message: Message]; cancelReply: [] }>()
const uploads = useUploads()
const { tasks, ready, attachments } = uploads
const field = useTemplateRef<HTMLTextAreaElement>('field')
const picker = useTemplateRef<HTMLInputElement>('picker')
const draft = shallowRef(localStorage.getItem('homeclip.draft') ?? '')
const sending = shallowRef(false)
const dragging = shallowRef(false)
const error = shallowRef('')
const canSend = computed(() => !sending.value && ready.value && (draft.value.trim() !== '' || tasks.value.length > 0))
// Reuse the client_id while the content is unchanged so a retried send is not duplicated.
let pending: { signature: string; clientId: string } | undefined
watch(draft, value => localStorage.setItem('homeclip.draft', value))
watch(() => reply, () => field.value?.focus())

async function send() {
  if (!canSend.value) return
  sending.value = true
  error.value = ''
  const content = { text: draft.value, attachments: attachments.value.map(file => file.id), reply_to: reply?.id ?? null }
  const signature = JSON.stringify(content)
  if (pending?.signature !== signature) pending = { signature, clientId: uniqueId() }
  try {
    const message = await api<Message>('/messages', { method: 'POST', body: JSON.stringify({ ...content, client_id: pending.clientId }) })
    draft.value = ''
    uploads.clear()
    pending = undefined
    emit('sent', message)
    emit('cancelReply')
  } catch (cause) { error.value = errorText(cause) }
  finally { sending.value = false }
}
function addFiles(files: FileList | null | undefined) {
  if (files?.length && !sending.value) uploads.add(Array.from(files))
}
function choose(event: Event) {
  const input = event.target as HTMLInputElement
  addFiles(input.files)
  input.value = ''
}
function drop(event: DragEvent) { dragging.value = false; addFiles(event.dataTransfer?.files) }
function paste(event: ClipboardEvent) {
  if (event.clipboardData?.files.length) { event.preventDefault(); addFiles(event.clipboardData.files) }
}
function keydown(event: KeyboardEvent) {
  if (event.key === 'Enter' && (event.ctrlKey || event.metaKey) && !event.isComposing) { event.preventDefault(); void send() }
}
async function remove(task: UploadTask) {
  try { await uploads.remove(task) } catch (cause) { error.value = errorText(cause) }
}
function status(task: UploadTask): string {
  const total = formatSize(task.file.size)
  switch (task.status.kind) {
    case 'queued': return '等待上传'
    case 'hashing': return `计算 SHA-256 ${formatSize(task.status.processed)} / ${total}`
    case 'uploading': return `${formatSize(task.uploaded)} / ${total}`
    case 'verifying': return '服务器校验中…'
    case 'ready': return `${total} · ${task.status.reused ? '秒传' : '已上传'}`
    case 'error': return task.status.message
  }
}
function progress(task: UploadTask): number {
  return task.status.kind === 'hashing' ? task.status.processed : task.uploaded
}
</script>

<template>
  <section class="composer" :class="{ dragging }" aria-label="发送消息"
    @dragover.prevent="dragging = true" @dragleave="dragging = false" @drop.prevent="drop">
    <div v-if="reply" class="reply">
      <span>回复 #{{ reply.id }} {{ reply.text || '附件消息' }}</span>
      <button class="icon-button" aria-label="取消回复" @click="emit('cancelReply')"><X :size="15" /></button>
    </div>
    <textarea ref="field" v-model="draft" aria-label="消息内容" placeholder="写点什么，或拖入、粘贴文件…（Ctrl+Enter 发送）"
      :disabled="sending" rows="3" @paste="paste" @keydown="keydown" />
    <ul v-if="tasks.length" class="uploads" aria-label="上传队列">
      <li v-for="task in tasks" :key="task.key">
        <div class="upload-info">
          <span class="name">{{ task.file.name }}</span>
          <span :class="{ danger: task.status.kind === 'error' }">{{ status(task) }}</span>
          <progress v-if="task.status.kind !== 'ready' && task.status.kind !== 'error'" :value="progress(task)" :max="task.file.size || 1" :aria-label="`${task.file.name} 进度`" />
        </div>
        <button v-if="task.status.kind === 'error'" class="icon-button" :aria-label="`重试 ${task.file.name}`" @click="uploads.retry(task)"><RotateCcw :size="15" /></button>
        <button class="icon-button" :disabled="sending" :aria-label="`移除 ${task.file.name}`" @click="remove(task)"><X :size="15" /></button>
      </li>
    </ul>
    <p v-if="error" class="inline-error" role="alert">{{ error }}</p>
    <div class="footer">
      <input ref="picker" class="visually-hidden" type="file" multiple aria-label="选择文件" :disabled="sending" @change="choose" />
      <button class="text-button" :disabled="sending" @click="picker?.click()"><Paperclip :size="16" />添加文件</button>
      <button class="send" :disabled="!canSend" @click="send">{{ sending ? '发送中…' : '发送' }}</button>
    </div>
  </section>
</template>

<style scoped>
.composer { border: 1px solid var(--line); border-radius: 12px; background: var(--surface); }
.composer.dragging { border-color: var(--accent); }
textarea { display: block; width: 100%; min-height: 90px; max-height: 45vh; padding: 14px 16px; resize: vertical; border: 0; outline: 0; background: none; line-height: 1.6; }
.reply { display: flex; align-items: center; justify-content: space-between; gap: 8px; margin: 10px 12px 0; padding: 4px 4px 4px 10px; background: var(--accent-soft); border-left: 2px solid var(--accent); font-size: 13px; }
.reply span { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.uploads { list-style: none; margin: 0; padding: 0 12px 8px; display: grid; gap: 6px; }
.uploads li { display: flex; align-items: center; gap: 6px; padding: 8px 10px; border: 1px solid var(--line); border-radius: 8px; }
.upload-info { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 2px; font-size: 12px; color: var(--muted); }
.name { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: 13px; color: var(--ink); }
progress { width: 100%; height: 3px; accent-color: var(--accent); }
.inline-error { margin: 0 16px; }
.footer { display: flex; align-items: center; padding: 6px 12px 10px; }
.send { margin-left: auto; border: 0; border-radius: 8px; padding: 7px 18px; background: var(--accent); color: #fff; font-weight: 600; }
</style>
