export function formatSize(size: number): string {
  const units = ['B', 'KiB', 'MiB', 'GiB', 'TiB']
  let value = size
  let index = 0
  while (value >= 1024 && index < units.length - 1) { value /= 1024; index++ }
  return index === 0 ? `${size} B` : `${value < 10 ? value.toFixed(1) : value.toFixed(0)} ${units[index]}`
}

export function formatDate(timestamp: number): string {
  return new Intl.DateTimeFormat('zh-CN', {
    month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit', hour12: false,
  }).format(timestamp)
}

/** navigator.clipboard needs a secure context, so plain LAN HTTP falls back to execCommand. */
export async function copyText(text: string): Promise<boolean> {
  try { await navigator.clipboard.writeText(text); return true } catch { /* fall through */ }
  const field = document.createElement('textarea')
  field.value = text
  field.style.cssText = 'position:fixed;opacity:0'
  document.body.append(field)
  field.select()
  let copied = false
  try { copied = document.execCommand('copy') } catch { /* unsupported */ }
  field.remove()
  return copied
}
