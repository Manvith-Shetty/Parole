import { profile } from '../config'

export type TokenKind = 'runner' | 'gateway'

const KEY: Record<TokenKind, string> = {
  runner: `parole.token.${profile}.runner`,
  gateway: `parole.token.${profile}.gateway`,
}

type Prompter = (kind: TokenKind, retry: boolean) => Promise<string | null>

let prompter: Prompter | null = null
let pending: Partial<Record<TokenKind, Promise<string | null>>> = {}

function storage(): Storage | null {
  try {
    return typeof window === 'undefined' ? null : window.sessionStorage
  } catch {
    return null
  }
}

export function readToken(kind: TokenKind): string | undefined {
  return storage()?.getItem(KEY[kind]) ?? undefined
}

export function saveToken(kind: TokenKind, token: string): void {
  storage()?.setItem(KEY[kind], token.trim())
}

export function clearToken(kind: TokenKind): void {
  storage()?.removeItem(KEY[kind])
}

export function setTokenPrompter(next: Prompter | null): void {
  prompter = next
  pending = {}
}

export async function askForToken(kind: TokenKind, retry = false): Promise<string | null> {
  if (!prompter) return null
  const inFlight = pending[kind]
  if (inFlight) return inFlight
  const asked = prompter(kind, retry).finally(() => {
    delete pending[kind]
  })
  pending[kind] = asked
  const token = await asked
  if (token && token.trim()) {
    saveToken(kind, token)
    return token.trim()
  }
  return null
}

export function bearer(kind: TokenKind): Record<string, string> {
  const token = readToken(kind)
  return token ? { authorization: `Bearer ${token}` } : {}
}

export async function withToken(kind: TokenKind, call: (auth: Record<string, string>) => Promise<Response>): Promise<Response> {
  const first = await call(bearer(kind))
  if (first.status !== 401) return first
  const hadToken = Boolean(readToken(kind))
  clearToken(kind)
  const token = await askForToken(kind, hadToken)
  if (!token) return first
  const second = await call({ authorization: `Bearer ${token}` })
  if (second.status === 401) clearToken(kind)
  return second
}
