<script setup lang="ts">
import { shallowRef, useTemplateRef } from 'vue'
import { Search } from '@lucide/vue'
import type { Message } from './api'
import { useFeed } from './useFeed'
import MessageCard from './components/MessageCard.vue'
import MessageComposer from './components/MessageComposer.vue'

const feed = useFeed()
const { messages, query, online, error, loading, nextBefore } = feed
const reply = shallowRef<Message | null>(null)
const composer = useTemplateRef<HTMLElement>('composer')

function chooseReply(message: Message) {
  reply.value = message
  composer.value?.scrollIntoView({ behavior: 'smooth', block: 'center' })
}
function sent(message: Message) {
  if (query.value) query.value = ''
  feed.upsert(message)
}
function removed(id: number) {
  feed.remove(id)
  if (reply.value?.id === id) reply.value = null
}
</script>

<template>
  <main class="page">
    <header class="header">
      <h1>homeclip</h1>
      <span class="status" :class="{ online }" role="status" :title="online ? '实时同步中' : '正在连接'">{{ online ? '已连接' : '连接中' }}</span>
      <label class="search">
        <Search :size="15" />
        <input v-model="query" type="search" placeholder="搜索文字或文件名" aria-label="搜索文字或文件名" />
      </label>
    </header>

    <div ref="composer"><MessageComposer :reply="reply" @sent="sent" @cancel-reply="reply = null" /></div>

    <p v-if="error" class="inline-error" role="alert">{{ error }}</p>
    <p v-if="!loading && !messages.length && !error" class="empty">{{ query ? '没有找到相关内容' : '还没有消息' }}</p>
    <section class="list" aria-label="消息" :aria-busy="loading">
      <MessageCard v-for="message in messages" :key="message.id" :message="message" @reply="chooseReply" @updated="feed.upsert" @removed="removed" />
    </section>
    <button v-if="nextBefore !== null" class="text-button more" :disabled="loading" @click="feed.loadOlder">加载更早的消息</button>
  </main>
</template>

<style scoped>
.page { max-width: 760px; margin: 0 auto; padding: 24px 20px 40px; }
.header { display: flex; align-items: center; gap: 12px; margin-bottom: 18px; }
h1 { font-size: 20px; font-weight: 700; margin: 0; }
.status { font-size: 12px; color: var(--muted); }
.status::before { content: ''; display: inline-block; width: 6px; height: 6px; border-radius: 50%; background: var(--danger); margin-right: 6px; vertical-align: middle; }
.status.online::before { background: #5a9a68; }
.search { margin-left: auto; display: flex; align-items: center; gap: 6px; color: var(--muted); border: 1px solid var(--line); border-radius: 8px; padding: 6px 10px; background: var(--surface); }
.search input { border: 0; outline: 0; background: none; width: 160px; min-width: 0; color: var(--ink); }
.list { display: flex; flex-direction: column; gap: 10px; margin-top: 16px; }
.empty { text-align: center; color: var(--muted); padding: 40px 0; }
.more { display: block; margin: 16px auto 0; }
@media (max-width: 480px) {
  .page { padding: 16px 12px 32px; }
  .search input { width: 110px; }
}
</style>
