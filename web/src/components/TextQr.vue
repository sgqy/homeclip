<script setup lang="ts">
import { onMounted, shallowRef, useTemplateRef } from 'vue'
import { X } from '@lucide/vue'
import QRCode from 'qrcode'

const { text } = defineProps<{ text: string }>()
const emit = defineEmits<{ close: [] }>()
const dialog = useTemplateRef<HTMLDialogElement>('dialog')
const image = shallowRef('')
const error = shallowRef('')

onMounted(async () => {
  dialog.value?.showModal()
  try {
    // The library picks the densest mode and smallest version; it throws when nothing fits.
    image.value = await QRCode.toDataURL(text, { errorCorrectionLevel: 'L', width: 720, margin: 2 })
  } catch {
    error.value = '这条消息超过单个二维码的容量，请在手机上打开 homeclip 查看。'
  }
})
function backdrop(event: MouseEvent) { if (event.target === dialog.value) emit('close') }
</script>

<template>
  <dialog ref="dialog" class="modal qr" aria-label="消息二维码" @cancel.prevent="emit('close')" @click="backdrop">
    <header class="modal-header">
      <strong>扫码获取原文</strong>
      <button class="icon-button" aria-label="关闭二维码" @click="emit('close')"><X :size="18" /></button>
    </header>
    <div class="body">
      <img v-if="image" :src="image" alt="包含消息原文的二维码" />
      <p v-if="error" class="inline-error" role="alert">{{ error }}</p>
    </div>
  </dialog>
</template>

<style scoped>
.qr { width: min(520px, calc(100vw - 24px)); }
.body { padding: 16px; }
img { display: block; width: 100%; }
</style>
