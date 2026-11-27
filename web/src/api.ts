export interface Attachment {
  id: string
  name: string
  size: number
  mime: string
  sha256: string
}

export interface Message {
  id: number
  text: string
  created_at: number
  updated_at: number
  reply_to: number | null
  reply_excerpt: string | null
  attachments: Attachment[]
}

export interface Page {
  messages: Message[]
  next_before: number | null
  cursor: number
}

export interface Upload extends Omit<Attachment, 'sha256'> {
  received: number
  uploaded: number
  /** Set once the server has verified the bytes. */
  sha256: string | null
}

export class ApiError extends Error {
  constructor(message: string, readonly status: number) { super(message) }
}

/** Calls `/api{path}`, sending a string body as JSON. Non-2xx responses throw ApiError. */
export async function request(path: string, options: RequestInit = {}): Promise<Response> {
  const headers = new Headers(options.headers)
  if (typeof options.body === 'string') headers.set('content-type', 'application/json')
  const response = await fetch(`/api${path}`, { ...options, headers })
  if (!response.ok) {
    const body = await response.json().catch(() => null) as { error?: string } | null
    throw new ApiError(body?.error ?? `请求失败（${response.status}）`, response.status)
  }
  return response
}

export async function api<T>(path: string, options?: RequestInit): Promise<T> {
  return await (await request(path, options)).json() as T
}

export function uniqueId(): string {
  // crypto.randomUUID needs a secure context; getRandomValues also works over LAN HTTP.
  return Array.from(crypto.getRandomValues(new Uint8Array(16)), b => b.toString(16).padStart(2, '0')).join('')
}

export function errorText(error: unknown): string {
  return error instanceof Error ? error.message : '操作失败，请重试'
}

export function fileUrl(file: Attachment, download = false): string {
  return `/api/files/${encodeURIComponent(file.id)}/content${download ? '?download=1' : ''}`
}
