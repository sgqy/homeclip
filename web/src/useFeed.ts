import { onBeforeUnmount, onMounted, shallowRef, watch } from 'vue'
import { ApiError, api, errorText, type Message, type Page } from './api'

interface Change { id: number; kind: 'upsert' | 'delete'; message_id: number }

const PAGE_SIZE = 40

/** Message list kept in sync over SSE: a snapshot page, then change events after its cursor. */
export function useFeed() {
  const messages = shallowRef<Message[]>([])
  const query = shallowRef('')
  const online = shallowRef(false)
  const error = shallowRef('')
  const loading = shallowRef(true)
  const nextBefore = shallowRef<number | null>(null)
  let source: EventSource | undefined
  let generation = 0
  let retry: ReturnType<typeof setTimeout> | undefined
  let events = Promise.resolve()

  function matches(message: Message) {
    const search = query.value.trim().toLowerCase()
    return message.text.toLowerCase().includes(search)
      || message.attachments.some(file => file.name.toLowerCase().includes(search))
  }

  function upsert(message: Message) {
    const list = messages.value
      .filter(item => item.id !== message.id)
      .map(item => item.reply_to === message.id ? { ...item, reply_excerpt: message.text.slice(0, 120) } : item)
    const oldest = list.at(-1)?.id ?? 0
    // Skip messages older than what is loaded; "load older" will bring them in.
    if (matches(message) && (nextBefore.value === null || message.id > oldest)) list.push(message)
    messages.value = list.sort((a, b) => b.id - a.id)
  }

  function remove(id: number) {
    messages.value = messages.value
      .filter(message => message.id !== id)
      .map(message => message.reply_to === id ? { ...message, reply_to: null, reply_excerpt: null } : message)
  }

  async function fetchPage(before: number | null) {
    const params = new URLSearchParams({ q: query.value.trim(), limit: String(PAGE_SIZE) })
    if (before !== null) params.set('before', String(before))
    return await api<Page>(`/messages?${params}`)
  }

  function onChange(current: number, change: Change) {
    events = events.then(async () => {
      if (current !== generation) return
      if (change.kind === 'delete') { remove(change.message_id); return }
      try {
        const message = await api<Message>(`/messages/${change.message_id}`)
        if (current === generation) upsert(message)
      } catch (cause) {
        if (cause instanceof ApiError && cause.status === 404) remove(change.message_id)
        else throw cause
      }
    }).catch(() => { if (current === generation) void refresh() })
  }

  /** Reload the newest page and reconnect the event stream. */
  async function refresh() {
    const current = ++generation
    clearTimeout(retry)
    source?.close()
    online.value = false
    loading.value = true
    error.value = ''
    try {
      const page = await fetchPage(null)
      if (current !== generation) return
      messages.value = page.messages
      nextBefore.value = page.next_before
      source = new EventSource(`/api/events?after=${page.cursor}`)
      source.onopen = () => { online.value = true }
      source.onerror = () => { online.value = false }
      source.addEventListener('reset', () => { void refresh() })
      source.addEventListener('change', event => onChange(current, JSON.parse(event.data) as Change))
    } catch (cause) {
      if (current !== generation) return
      error.value = errorText(cause)
      retry = setTimeout(() => { void refresh() }, 3000)
    } finally {
      if (current === generation) loading.value = false
    }
  }

  async function loadOlder() {
    if (nextBefore.value === null || loading.value) return
    const current = generation
    loading.value = true
    try {
      const page = await fetchPage(nextBefore.value)
      if (current !== generation) return
      const known = new Set(messages.value.map(message => message.id))
      messages.value = [...messages.value, ...page.messages.filter(message => !known.has(message.id))]
      nextBefore.value = page.next_before
    } catch (cause) {
      error.value = errorText(cause)
    } finally {
      if (current === generation) loading.value = false
    }
  }

  watch(query, (_, __, cleanup) => {
    const timer = setTimeout(() => { void refresh() }, 250)
    cleanup(() => clearTimeout(timer))
  })
  function visibility() { if (document.visibilityState === 'visible' && !online.value) void refresh() }
  onMounted(() => { void refresh(); document.addEventListener('visibilitychange', visibility) })
  onBeforeUnmount(() => {
    generation++; source?.close(); clearTimeout(retry)
    document.removeEventListener('visibilitychange', visibility)
  })
  return { messages, query, online, error, loading, nextBefore, refresh, loadOlder, upsert, remove }
}
