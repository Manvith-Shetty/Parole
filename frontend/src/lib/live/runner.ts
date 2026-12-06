import { config } from '../config'
import type { PolicyDecision } from '../gateway/types'
import { withToken } from '../auth/adminToken'

export interface AssetInfo {
  id: string
  symbol: string
  decimals: number
}

export interface PriceModel {
  per_1k_input: number
  per_1k_output: number
  minimum: number
}

export interface JobSpec {
  image: string
  command: string
  minutes: number
  extend?: string
}

export interface ComputeResource {
  id: string
  name: string
  agent: string
  image: string
  command: string
  started_at: string
  expires_at: string
  status: string
  paid_by: string[]
  logs: string
}

export interface ComputeOffer {
  per_minute: number
  max_minutes: number
  images: string[]
  limits: string
}

export interface DiscoveredProvider {
  base_url: string
  source?: 'hcs' | 'configured'
  manifest?: { provider: string; model: string; category?: string; description?: string }
  error?: string
}

export type RunStep =
  | {
      step: 'start'
      agent: string
      service: string
      payer: string
      prompt: string
      budget_atomic: number
      max_output_tokens: number
    }
  | { step: 'discovered'; providers: DiscoveredProvider[] }
  | { step: 'no_provider'; service: string; unavailable?: boolean }
  | { step: 'planned'; job: JobSpec; planner: string; note?: string | null }
  | {
      step: 'quote'
      base_url: string
      provider: string
      model: string
      category?: string
      pricing: PriceModel
      input_tokens: number
      max_output_tokens: number
      amount: number
      asset: AssetInfo
      network: string
      pay_to: string
      facilitator: string
      quote_id: string
    }
  | { step: 'quote_failed'; base_url: string; message: string }
  | { step: 'over_budget'; budget_atomic: number; cheapest: number; asset: AssetInfo }
  | { step: 'authorization'; provider: string; quote_id: string; decision: PolicyDecision }
  | { step: 'authorization_failed'; provider: string; message: string }
  | { step: 'denied'; decision: PolicyDecision | null }
  | { step: 'selected'; provider: string; amount: number; asset: AssetInfo; passed_over: number; quote_id: string }
  | { step: 'payment_required'; requirements: unknown }
  | { step: 'refused'; reason: string }
  | { step: 'paying'; payer: string }
  | { step: 'payment_failed'; message: string }
  | { step: 'service_failed'; reason: string; provider?: string; trying_next?: boolean }
  | { step: 'settled'; transaction: string; network: string; payer: string; explorer: string }
  | {
      step: 'result'
      provider: string
      model: string
      completion: string
      usage: { input_tokens: number; output_tokens: number }
      charged: number
      unused_output_credit: number
      asset: AssetInfo
      quote_id: string
      resource?: ComputeResource | null
      base_url?: string
    }
  | { step: 'audited'; topic: string; sequence: number; consensus_timestamp: string }
  | { step: 'audit_pending'; topic: string | null }
  | { step: 'error'; message: string }
  | { step: 'done'; elapsed_ms: number }

export type QuarantineMode = 'off' | 'mock' | 'ens'

export interface RunnerInfo {
  payer: string
  providers: string[]
  topic?: string | null
  max_atomic: number
  max_output_tokens: number
  requires_token: boolean
  planner?: string | null
  quarantine?: QuarantineMode
  trader?: boolean
  agent_accounts?: 'on' | 'off'
}

export interface ProviderEntry {
  base_url: string
  source?: 'hcs' | 'configured'
  manifest?: {
    category?: string
    description?: string
    compute?: ComputeOffer
    ops?: { project: string; per_action: number; actions: string[]; services: string[] }
    provider: string
    model: string
    base_url: string
    network: string
    pay_to: string
    asset: AssetInfo
    pricing: PriceModel
    facilitator: string
    receipts_topic?: string | null
  }
  error?: string
}

export interface RunRequest {
  agent: string
  service?: string
  job?: JobSpec
  provider?: string
  prompt?: string
  max_output_tokens?: number
  budget_atomic?: number
}

export function runnerUrl(path: string): string {
  return `${config.runnerUrl}${path}`
}

export async function failure(response: Response): Promise<Error> {
  const text = await response.text().catch(() => '')
  let message: string | undefined
  try {
    message = (JSON.parse(text) as { error?: string }).error
  } catch {
    message = undefined
  }
  if (message) return new Error(message)
  if (response.status === 401) return new Error('The runner needs its admin token for this. Enter it when asked.')
  if (response.status === 502 || response.status === 504 || response.status === 500) {
    return new Error("The agent runner isn't answering. Start it with `cargo run -p agent --bin agent-runner`.")
  }
  return new Error(text || `Agent runner answered ${response.status}`)
}

export async function getRunner(signal?: AbortSignal): Promise<RunnerInfo> {
  const response = await fetch(runnerUrl('/v1/runner'), { signal })
  if (!response.ok) throw await failure(response)
  return (await response.json()) as RunnerInfo
}

export interface ProviderResources {
  base_url: string
  provider: string
  resources: ComputeResource[] | null
}

export async function getResources(signal?: AbortSignal): Promise<ProviderResources[]> {
  const response = await fetch(runnerUrl('/v1/resources'), { signal })
  if (!response.ok) throw await failure(response)
  return ((await response.json()) as { providers: ProviderResources[] }).providers
}

export async function stopResource(baseUrl: string, id: string): Promise<void> {
  const response = await withToken('runner', (auth) =>
    fetch(runnerUrl('/v1/resources/stop'), {
      method: 'POST',
      headers: { ...auth, 'content-type': 'application/json' },
      body: JSON.stringify({ base_url: baseUrl, id }),
    }),
  )
  if (!response.ok) throw await failure(response)
}

export async function getProviders(signal?: AbortSignal): Promise<ProviderEntry[]> {
  const response = await fetch(runnerUrl('/v1/providers'), { signal })
  if (!response.ok) throw await failure(response)
  return ((await response.json()) as { providers: ProviderEntry[] }).providers
}

export async function runAgent(
  request: RunRequest,
  onStep: (step: RunStep) => void,
  signal?: AbortSignal,
): Promise<void> {
  const response = await withToken('runner', (auth) =>
    fetch(runnerUrl('/v1/run'), {
      method: 'POST',
      headers: { ...auth, 'content-type': 'application/json', accept: 'text/event-stream' },
      body: JSON.stringify(request),
      signal,
    }),
  )
  if (!response.ok || !response.body) throw await failure(response)

  const reader = response.body.pipeThrough(new TextDecoderStream()).getReader()
  let buffer = ''
  for (;;) {
    const { value, done } = await reader.read()
    if (done) break
    buffer += value
    const frames = buffer.split(/\r?\n\r?\n/)
    buffer = frames.pop() ?? ''
    for (const frame of frames) {
      const data = frame
        .split(/\r?\n/)
        .filter((line) => line.startsWith('data:'))
        .map((line) => line.slice(5).trimStart())
        .join('\n')
      if (!data) continue
      let parsed: RunStep | null = null
      try {
        parsed = JSON.parse(data) as RunStep
      } catch {
        parsed = null
      }
      if (parsed) onStep(parsed)
    }
  }
}

export function fromAtomic(amount: number, asset: AssetInfo): number {
  return amount / 10 ** asset.decimals
}

export function readRequirements(requirements: unknown): {
  scheme?: string
  network?: string
  amount?: string
  payTo?: string
  asset?: string
  feePayer?: string
} {
  const root = (requirements ?? {}) as { accepts?: unknown[] }
  const first = (Array.isArray(root.accepts) ? root.accepts[0] : root) as Record<string, unknown> | undefined
  if (!first || typeof first !== 'object') return {}
  const str = (v: unknown) => (typeof v === 'string' || typeof v === 'number' ? String(v) : undefined)
  return {
    scheme: str(first.scheme),
    network: str(first.network),
    amount: str(first.amount ?? first.maxAmountRequired),
    payTo: str(first.payTo),
    asset: str(first.asset),
    feePayer: str((first.extra as Record<string, unknown> | undefined)?.feePayer),
  }
}

export type TradeStep = { step: string; pass?: 'tainted' | 'clean'; [key: string]: unknown }

export interface TradeRefusal {
  reason: string
  blocker: string
  detail: string
}

export interface TradePass {
  pass: 'tainted' | 'clean'
  traded: boolean
  skipped?: boolean
  decision?: string
  tx?: string
  refusal?: TradeRefusal | null
  error?: string
}

export interface TradeOutcome {
  status: 'done' | 'failed'
  reason?: string
  with_news?: TradePass
  prices_only?: TradePass | null
}

export interface TradeResult {
  agent: string
  account: string
  outcome: TradeOutcome
  steps: TradeStep[]
}

export async function trade(body: { news?: string; source?: string }): Promise<TradeResult> {
  const response = await withToken('runner', (auth) =>
    fetch(runnerUrl('/v1/trade'), {
      method: 'POST',
      headers: { ...auth, 'content-type': 'application/json' },
      body: JSON.stringify(body),
    }),
  )
  if (!response.ok) throw await failure(response)
  return (await response.json()) as TradeResult
}
