<script setup lang="ts">
import { shallowRef } from 'vue'
import { api, errorText, request, type Message } from '../api'
import { copyText, formatDate } from '../format'
import AttachmentCard from './AttachmentCard.vue'
import TextQr from './TextQr.vue'

const { message } = defineProps<{ message: Message }>()
const emit = defineEmits<{ reply: [message: Message]; updated: [message: Message]; removed: [id: number] }>()
const copied = shallowRef(false)
const qr = shallowRef(false)
const editing = shallowRef(false)
const draft = shallowRef('')
const busy = shallowRef(false)
const error = shallowRef('')

async function copy() {
  copied.value = await copyText(message.text)
  error.value = copied.value ? '' : '浏览器不允许复制，请手动选中文字'
  if (copied.value) setTimeout(() => { copied.value = false }, 1500)
}
function edit() { draft.value = message.text; editing.value = true; error.value = '' }
async function run(action: () => Promise<void>) {
  busy.value = true; error.value = ''
  try { await action() } catch (cause) { error.value = errorText(cause) } finally { busy.value = false }
}
const save = () => run(async () => {
  emit('updated', await api<Message>(`/messages/${message.id}`, { method: 'PATCH', body: JSON.stringify({ text: draft.value }) }))
  editing.value = false
})
function remove() {
  if (!confirm('删除这条消息及其附件？')) return
  void run(async () => {
    await request(`/messages/${message.id}`, { method: 'DELETE' })
    emit('removed', message.id)
  })
}
</script>

<template>
  <article class="card" :data-message-id="message.id">
    <div class="meta">
      <time :datetime="new Date(message.created_at).toISOString()">{{ formatDate(message.created_at) }}</time>
      <span v-if="message.updated_at > message.created_at">已编辑</span>
      <span class="id">#{{ message.id }}</span>
    </div>
    <div v-if="message.reply_to" class="quote">回复 #{{ message.reply_to }} · {{ message.reply_excerpt || '附件消息' }}</div>
    <template v-if="editing">
      <textarea v-model="draft" aria-label="编辑消息" rows="4" :disabled="busy" />
      <div class="actions">
        <button class="text-button" :disabled="busy" @click="editing = false">取消</button>
        <button class="text-button" :disabled="busy" @click="save">保存</button>
      </div>
    </template>
    <p v-else-if="message.text" class="text">{{ message.text }}</p>
    <div v-if="message.attachments.length" class="attachments">
      <AttachmentCard v-for="file in message.attachments" :key="file.id" :file="file" />
    </div>
    <div v-if="!editing" class="actions">
      <button v-if="message.text" class="text-button" @click="copy">{{ copied ? '已复制' : '复制' }}</button>
      <button v-if="message.text" class="text-button" @click="qr = true">二维码</button>
      <button class="text-button" @click="emit('reply', message)">回复</button>
      <span class="spacer" />
      <button class="text-button" :disabled="busy" @click="edit">编辑</button>
      <button class="text-button danger" :disabled="busy" @click="remove">删除</button>
    </div>
    <p v-if="error" class="inline-error" role="alert">{{ error }}</p>
    <TextQr v-if="qr" :text="message.text" @close="qr = false" />
  </article>
</template>

<style scoped>
.card { padding: 12px 16px 4px; background: var(--surface); border: 1px solid var(--line); border-radius: 12px; }
.meta { display: flex; gap: 8px; font-size: 12px; color: var(--muted); }
.id { margin-left: auto; font-family: ui-monospace, Consolas, monospace; }
.quote { margin-top: 8px; padding: 4px 10px; border-left: 2px solid var(--line); color: var(--muted); font-size: 13px; overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
.text { white-space: pre-wrap; overflow-wrap: anywhere; line-height: 1.7; margin: 8px 0; tab-size: 4; }
textarea { width: 100%; margin-top: 8px; padding: 8px 10px; border: 1px solid var(--line); border-radius: 8px; background: var(--canvas); resize: vertical; }
.attachments { display: grid; grid-template-columns: repeat(auto-fill, minmax(260px, 1fr)); gap: 6px; margin: 8px 0; }
.actions { display: flex; align-items: center; gap: 12px; }
.spacer { flex: 1; }
</style>
