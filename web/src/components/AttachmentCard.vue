<script setup lang="ts">
import { shallowRef } from 'vue'
import { Download, File } from '@lucide/vue'
import { fileUrl, type Attachment } from '../api'
import { formatSize } from '../format'
import FilePreview from './FilePreview.vue'

const { file } = defineProps<{ file: Attachment }>()
const preview = shallowRef(false)
</script>

<template>
  <div class="attachment">
    <button class="open" :aria-label="`预览 ${file.name}`" @click="preview = true">
      <File :size="18" />
      <span class="name">{{ file.name }}</span>
      <span class="size">{{ formatSize(file.size) }}</span>
    </button>
    <a class="icon-button" :href="fileUrl(file, true)" :aria-label="`保存 ${file.name}`"><Download :size="17" /></a>
    <FilePreview v-if="preview" :file="file" @close="preview = false" />
  </div>
</template>

<style scoped>
.attachment { display: flex; align-items: center; gap: 2px; padding-right: 4px; border: 1px solid var(--line); border-radius: 8px; min-width: 0; }
.open { display: flex; align-items: center; gap: 8px; flex: 1; min-width: 0; padding: 8px 10px; border: 0; background: none; text-align: left; color: var(--accent); }
.name { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--ink); }
.size { font-size: 12px; color: var(--muted); white-space: nowrap; }
</style>
