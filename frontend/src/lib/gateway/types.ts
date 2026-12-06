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

export interface ServiceManifest {
  provider: string
  model: string
  base_url: string
  quote_url: string
  infer_url: string
  network: string
  pay_to: string
  asset: AssetInfo
  pricing: PriceModel
  facilitator: string
  receipts_topic: string | null
  x402_version: number
  category?: string
  description?: string
  compute?: { per_minute: number; max_minutes: number; images: string[]; limits: string }
  ops?: { project: string; per_action: number; actions: string[]; services: string[] }
}

export interface ServiceAnnouncement {
  kind: string
  provider: string
  category: string
  model: string
  base_url: string
  network: string
  asset: string
  pricing: PriceModel
  announced_at: string
  per_minute?: number
}

export interface PolicyCheck {
  id: 'active' | 'quarantine' | 'authority' | 'per_call' | 'rate' | 'service' | 'asset' | 'expiry'
  label: string
  status: 'pass' | 'fail' | 'skipped'
  node?: string
  detail?: string
}

export interface PolicyDecision {
  approved: boolean
  agent: string
  amount: number
  service: string
  asset: string
  reason: string | null
  blocked_by: string | null
  violation: string | null
  checks: PolicyCheck[]
  path: MandateHop[]
  spent: Record<string, number>
  ledger_error: string | null
  provider: string
}

export interface MandateHop {
  name: string
  budget: number
  expires_at: string
}

export interface Usage {
  input_tokens: number
  output_tokens: number
}

export interface Receipt {
  kind: string
  provider: string
  quote_id: string
  payer: string
  pay_to: string
  amount: number
  asset: string
  network: string
  transaction_id: string
  usage: Usage
  settled_at: string
  mandate_path: MandateHop[]
  service?: string
  resource?: string
}

export interface ComputeEvent {
  kind: string
  provider: string
  resource: string
  agent: string
  reason: 'expired' | 'revoked' | 'stopped' | string
  at: string
}

export interface QuarantineMessage {
  kind: string
  agent: string
  quarantined?: unknown
  reason?: unknown
  because?: unknown
  mode?: unknown
  proof?: unknown
  at?: unknown
  release_at?: unknown
  release_schedule?: unknown
  release_id?: unknown
}

export interface ReleaseMessage {
  kind: string
  agent: string
  reason?: unknown
  release_id?: unknown
  scheduled_at?: unknown
  release_at?: unknown
}

export interface AllowanceMessage {
  kind: string
  agent: string
  account?: unknown
  treasury?: unknown
  token?: unknown
  allowance?: unknown
  because?: unknown
  tx?: unknown
  at?: unknown
}

export interface Refusal {
  kind: string
  provider: string
  quote_id: string
  agent: string
  amount: number
  asset: string
  network: string
  blocked_by: string
  violation: Violation | (string & {})
  limit?: number
  reason: string
  refused_at: string
  service?: string
}

export type Violation =
  | 'unresolvable'
  | 'unavailable'
  | 'expired'
  | 'over_budget'
  | 'insufficient_authority'
  | 'over_per_call_limit'
  | 'service_not_permitted'
  | 'asset_not_permitted'
  | 'quarantined'
  | 'over_rate'
  | 'not_signed'

export interface SpentReport {
  asset: AssetInfo
  total: Record<string, number>
  last_minute: Record<string, number>
  ledger_error: string | null
}
