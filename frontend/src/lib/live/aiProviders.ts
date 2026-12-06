import { bearer, withToken, type TokenKind } from '../auth/adminToken'
import { config } from '../config'
import { runnerUrl } from './runner'

export type ProviderId = 'anthropic' | 'openai' | 'huggingface' | 'custom'

export interface ProviderInfo {
  id: ProviderId
  label: string
  configured: boolean
  key: string | null
  model: string | null
  base_url: string | null
  default_model: string
  default_base_url: string | null
  needs_key: boolean
  suggested_models: string[]
}

export interface AiSettings {
  active: ProviderId | null
  model: string | null
  base_url: string | null
  source: 'dashboard' | 'environment' | 'none'
  error: string | null
  file: string
  providers: ProviderInfo[]
}

export interface ProviderUpdate {
  provider: ProviderId
  api_key?: string
  model?: string
  base_url?: string
}

export const AI_TARGETS: { kind: TokenKind; label: string; use: string }[] = [
  { kind: 'runner', label: 'Agent runner', use: 'plans compute jobs for the agents' },
  { kind: 'gateway', label: 'Gateway', use: 'answers the paid inference requests' },
]

function url(kind: TokenKind, path: string): string {
  return kind === 'runner' ? runnerUrl(path) : `${config.gatewayUrl}${path}`
}

export class LockedError extends Error {}

async function read(response: Response): Promise<AiSettings> {
  const body = (await response.json().catch(() => ({}))) as AiSettings & { error?: string }
  if (response.status === 401) throw new LockedError(body.error ?? 'needs the admin token')
  if (!response.ok) throw new Error(body.error ?? `answered ${response.status}`)
  return body
}

export async function getAiSettings(kind: TokenKind, ask = false): Promise<AiSettings> {
  const call = (auth: Record<string, string>) => fetch(url(kind, '/v1/admin/ai'), { headers: auth })
  return read(ask ? await withToken(kind, call) : await call(bearer(kind)))
}

export async function saveAiProvider(kind: TokenKind, update: ProviderUpdate): Promise<AiSettings> {
  return read(
    await withToken(kind, (auth) =>
      fetch(url(kind, '/v1/admin/ai'), {
        method: 'POST',
        headers: { 'content-type': 'application/json', ...auth },
        body: JSON.stringify(update),
      }),
    ),
  )
}

export async function forgetAiProvider(kind: TokenKind, provider: ProviderId): Promise<AiSettings> {
  return read(await withToken(kind, (auth) => fetch(url(kind, `/v1/admin/ai/${provider}`), { method: 'DELETE', headers: auth })))
}
