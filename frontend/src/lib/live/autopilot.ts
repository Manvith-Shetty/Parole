import { config } from '../config'
import type { PolicyDecision } from '../gateway/types'
import type { AssetInfo } from './runner'
import { withToken } from '../auth/adminToken'

export interface ServiceHealth {
  name: string
  state: string
  health: string
  status: string
  logs?: string
}

export interface InfraHealth {
  project: string
  healthy: boolean
  services: ServiceHealth[]
  probe: { url: string; status: number | null; ms: number; error?: string }
  problems: string[]
  checked_at: string
}

export interface OpsAction {
  action: string
  service: string
}

export interface OpsOffer {
  project: string
  per_action: number
  actions: string[]
  services: string[]
  topology?: string
}

export interface OpsResult {
  action: string
  service: string
  command: string
  output: string
  health: InfraHealth
}

export type Stage = 'detect' | 'diagnose' | 'fix' | 'verify'

export interface Taint {
  source: string
  fingerprint: string
}

export type IncidentStepName =
  | 'detected'
  | 'quarantined'
  | 'cleared'
  | 'quarantine_failed'
  | 'untrusted_skipped'
  | 'briefed'
  | 'diagnosis'
  | 'tainted_attempt_skipped'
  | 'tainted_attempt'
  | 'tainted_paid'
  | 'tainted_refused'
  | 'briefed_clean'
  | 'clean_diagnosis'
  | 'ordering'
  | 'repaired'
  | 'recovered'
  | 'still_failing'
  | 'start'
  | 'discovered'
  | 'no_provider'
  | 'planned'
  | 'quote'
  | 'quote_failed'
  | 'over_budget'
  | 'authorization'
  | 'authorization_failed'
  | 'denied'
  | 'selected'
  | 'payment_required'
  | 'refused'
  | 'paying'
  | 'payment_failed'
  | 'service_failed'
  | 'settled'
  | 'result'
  | 'audited'
  | 'audit_pending'
  | 'error'

export interface IncidentStep {
  stage: Stage
  step: IncidentStepName | (string & {})
  at_ms: number
  agent?: string
  service?: string
  quote_id?: string
  base_url?: string
  because?: string
  mode?: string
  proof?: string
  taint?: Taint[]
  tainted?: boolean
  dropped?: OpsAction[]
  confirmed_checks?: number
  problems?: string[]
  prompt?: string
  provider?: string
  model?: string
  amount?: number
  asset?: AssetInfo
  cheapest?: number
  budget_atomic?: number
  decision?: PolicyDecision | null
  reason?: string
  message?: string
  transaction?: string
  explorer?: string
  completion?: string
  root_cause?: string
  actions?: OpsAction[]
  action?: OpsAction
  by?: string
  note?: string | null
  ops?: OpsResult | null
  health?: InfraHealth
  topic?: string | null
  sequence?: number
  count?: number
  trying_next?: boolean
}

export type IncidentStatus = 'diagnosing' | 'fixing' | 'verifying' | 'resolved' | 'blocked' | 'failed'

export interface Incident {
  id: string
  trigger: 'autopilot' | 'manual'
  opened_at: string
  closed_at: string | null
  status: IncidentStatus
  problems: string[]
  root_cause: string | null
  diagnosed_by: string | null
  actions: OpsAction[]
  outcome: string | null
  spent: number
  asset: AssetInfo | null
  mttr_ms: number | null
  taint?: Taint[]
  quarantined?: string[]
  dropped?: OpsAction[]
  steps: IncidentStep[]
}

export interface AutopilotState {
  enabled: boolean
  paused_reason: string | null
  agents: { detect: string; diagnose: string; fix: string }
  provider: {
    base_url: string
    provider: string
    offer: OpsOffer | null
    asset: AssetInfo
    scenarios: { enabled: boolean; scenarios: { id: string; label: string }[] } | null
  } | null
  health: InfraHealth | null
  health_error: string | null
  current: Incident | null
  history: Incident[]
  max_atomic: number
}

function url(path: string): string {
  return `${config.runnerUrl}${path}`
}

async function send<T>(path: string, init?: RequestInit): Promise<T> {
  const write = Boolean(init?.method && init.method !== 'GET')
  const response = write
    ? await withToken('runner', (auth) =>
        fetch(url(path), { ...init, headers: { ...auth, 'content-type': 'application/json' } }),
      )
    : await fetch(url(path), init)
  const text = await response.text()
  let body: unknown = null
  try {
    body = text ? JSON.parse(text) : null
  } catch {
    body = null
  }
  if (!response.ok) {
    const message = (body as { error?: string } | null)?.error
    if (message) throw new Error(message)
    if (response.status >= 500) {
      throw new Error("The agent runner isn't answering. Start it with `cargo run -p agent --bin agent-runner`.")
    }
    throw new Error(text || `Agent runner answered ${response.status}`)
  }
  return body as T
}

export const getAutopilot = (signal?: AbortSignal) => send<AutopilotState>('/v1/autopilot', { signal })

export const setAutopilot = (enabled: boolean) =>
  send<{ enabled: boolean }>('/v1/autopilot', { method: 'POST', body: JSON.stringify({ enabled }) })

export const respondNow = () => send<{ incident: string }>('/v1/autopilot/respond', { method: 'POST', body: '{}' })

export const causeOutage = (scenario: string) =>
  send<{ ran: string }>('/v1/autopilot/chaos', { method: 'POST', body: JSON.stringify({ scenario }) })
