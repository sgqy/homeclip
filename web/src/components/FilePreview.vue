<script setup lang="ts">
import { computed, onMounted, shallowRef, useTemplateRef } from 'vue'
import { Download, X } from '@lucide/vue'
import { errorText, fileUrl, type Attachment } from '../api'
import { formatSize } from '../format'

const TEXT_LIMIT = 1024 * 1024
const TEXT_EXTENSIONS = new Set(['txt', 'md', 'json', 'yaml', 'yml', 'toml', 'ini', 'conf', 'log', 'csv', 'tsv', 'rs', 'js', 'ts', 'vue', 'css', 'html', 'xml', 'sql', 'sh', 'bat', 'ps1', 'py', 'go', 'c', 'h', 'cpp', 'srt', 'vtt'])

const { file } = defineProps<{ file: Attachment }>()
const emit = defineEmits<{ close: [] }>()
const dialog = useTemplateRef<HTMLDialogElement>('dialog')
const url = fileUrl(file)
const kind = computed(() => {
  const type = file.mime.split('/')[0]
  if (type === 'image' || type === 'video' || type === 'audio') return type
  const extension = file.name.split('.').at(-1)?.toLowerCase() ?? ''
  return type === 'text' || TEXT_EXTENSIONS.has(extension) ? 'text' : 'other'
})
const bytes = shallowRef<ArrayBuffer | null>(null)
const encoding = shallowRef('utf-8')
const error = shallowRef('')
const text = computed(() => bytes.value && new TextDecoder(encoding.value).decode(bytes.value))

onMounted(async () => {
  dialog.value?.showModal()
  if (kind.value !== 'text') return
  try {
    const response = await fetch(url, { headers: { Range: `bytes=0-${TEXT_LIMIT - 1}` } })
    if (!response.ok) throw new Error(`读取失败（${response.status}）`)
    bytes.value = await response.arrayBuffer()
  } catch (cause) { error.value = errorText(cause) }
})
function backdrop(event: MouseEvent) { if (event.target === dialog.value) emit('close') }
</script>

<template>
  <dialog ref="dialog" class="modal preview" aria-label="文件预览" @cancel.prevent="emit('close')" @click="backdrop">
    <header class="modal-header">
      <strong>{{ file.name }}</strong>
      <a class="icon-button" :href="fileUrl(file, true)" aria-label="保存原文件"><Download :size="18" /></a>
      <button class="icon-button" aria-label="关闭预览" @click="emit('close')"><X :size="18" /></button>
    </header>
    <div class="body">
      <p class="info">{{ formatSize(file.size) }} · {{ file.mime }}<br /><span class="hash">SHA-256 {{ file.sha256 }}</span></p>
      <img v-if="kind === 'image'" :src="url" :alt="file.name" @error="error = '浏览器无法显示此图片'" />
      <video v-else-if="kind === 'video'" :src="url" controls playsinline preload="metadata" @error="error = '浏览器无法播放此视频'" />
      <audio v-else-if="kind === 'audio'" :src="url" controls preload="metadata" @error="error = '浏览器无法播放此音频'" />
      <template v-else-if="kind === 'text'">
        <select v-model="encoding" aria-label="文本编码">
          <option value="utf-8">UTF-8</option>
          <option value="gb18030">GB18030</option>
          <option value="utf-16le">UTF-16 LE</option>
          <option value="utf-16be">UTF-16 BE</option>
        </select>
        <span v-if="file.size > TEXT_LIMIT" class="info"> 仅显示前 {{ formatSize(TEXT_LIMIT) }}，完整内容请保存</span>
        <pre>{{ text ?? '读取中…' }}</pre>
      </template>
      <p v-else class="info">此文件无法在浏览器中预览，请保存后打开。</p>
      <p v-if="error" class="inline-error" role="alert">{{ error }}，可以保存原文件</p>
    </div>
  </dialog>
</template>

<style scoped>
.preview { width: min(960px, calc(100vw - 24px)); }
.body { padding: 12px 16px 16px; }
.info { font-size: 12px; color: var(--muted); margin: 0 0 10px; }
.hash { font-family: ui-monospace, Consolas, monospace; overflow-wrap: anywhere; user-select: all; }
img, video { display: block; max-width: 100%; max-height: 72vh; margin: auto; }
video { width: 100%; }
audio { width: 100%; }
select { padding: 4px; border: 1px solid var(--line); border-radius: 6px; background: var(--surface); }
pre { max-height: 60vh; overflow: auto; white-space: pre-wrap; overflow-wrap: anywhere; margin: 10px 0 0; padding: 12px; border-radius: 8px; background: var(--canvas); font: 13px/1.6 ui-monospace, Consolas, monospace; }
</style>
