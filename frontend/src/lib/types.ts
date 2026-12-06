export type AgentStatus = 'active' | 'warning' | 'expired' | 'suspended' | 'revoked'

export type ResourceKind =
  | 'compute'
  | 'storage'
  | 'database'
  | 'inference'
  | 'networking'
  | 'secrets'
  | 'ops'
  | 'swap'

export interface PermissionLimits {
  transaction?: number
  daily?: number
  monthly?: number
}

export interface Permission {
  resource: ResourceKind
  allowed: boolean
  limits?: PermissionLimits
}

export interface Agent {
  id: string
  name: string
  description: string

  parentId?: string
  children: string[]

  authority: number
  spent: number

  status: AgentStatus

  createdAt: string
  expiresAt?: string
  onExpiry: 'revoke' | 'freeze'

  permissions: Permission[]
  policyId?: string

  account: string

  mandate?: LiveMandate

  agentContext?: AgentContextRecord

  parole?: ParoleDate

  hedera?: AgentHederaAccount
}

export interface AgentHederaAccount {
  accountId?: string
  evmAddress?: string
  treasury?: string
  usdcBalance?: number
  allowance?: number
  normalAllowance?: number
  quarantineAllowance?: number
  status?: string
  error?: string
  allowanceTx?: string
  allowanceBecause?: string
  quarantined?: boolean
  hashscan?: string
}

export interface ParoleDate {
  reason: string
  releaseAt: string
  scheduleId?: string
  releaseId?: string
  by?: string
}

export interface AgentContextRecord {
  ensName: string
  value?: string
}

export interface LiveMandate {
  name: string
  label: string
  registry: string
  subregistry?: string
  resolver?: string
  maxPerCall: number
  ratePerMinute: number
  allowedServices: string[]
  allowedAssets: string[]
  swapBudget?: number
  swapMaxPerCall?: number
  quarantined?: string
  quarantinedBy?: string
  quarantineAllows: string[]
  quarantineMaxPerCall: number
  quarantineSwapMaxPerCall?: number
  signer?: string
  canParent: boolean
  createdTx?: string
  recordsError?: string
  mintSource?: 'registrar' | 'direct'
  locked?: boolean
  transferable?: boolean
}

export type ActivityKind =
  | 'payment.approved'
  | 'payment.blocked'
  | 'agent.created'
  | 'authority.delegated'
  | 'agent.revoked'
  | 'agent.renewed'
  | 'policy.changed'
  | 'compute.stopped'
  | 'agent.quarantined'
  | 'agent.cleared'
  | 'agent.released'
  | 'allowance.set'

export type Network = 'hedera-testnet' | 'hedera-mainnet' | 'ethereum'

export interface ActivityEvent {
  id: string
  kind: ActivityKind
  agentId: string

  amount?: number
  service?: string
  reason?: string
  targetAgentId?: string
  policyId?: string

  policyLimit?: number
  dailyUsage?: number
  dailyLimit?: number

  timestamp: string
  txId?: string
  network: Network

  explorerUrl?: string
  explorerLabel?: string
  assetSymbol?: string
  counted?: boolean
  mandatePath?: Array<{ name: string; budget: number; expiresAt: string }>
  blockedBy?: string
  payer?: string
  source?: 'hcs' | 'gateway' | 'ens'
  hcsSequence?: number
  category?: string
  resource?: string
  proofLabel?: string
  scheduleId?: string
  hederaAccount?: string
  treasury?: string
}

export interface Policy {
  id: string
  name: string
  description: string
  active: boolean
  maxTransaction: number
  dailyLimit: number
  monthlyLimit: number
  services: ResourceKind[]
  providers: string[]
  live?: {
    budget: number
    maxPerCall: number
    ratePerMinute: number
    allowedServices: string[]
    allowedAssets: string[]
    swapBudget?: number
    swapMaxPerCall?: number
    quarantined?: string
    quarantinedBy?: string
    quarantineAllows: string[]
    quarantineMaxPerCall: number
    quarantineSwapMaxPerCall?: number
    resolver?: string
  }
}

export interface Service {
  id: string
  name: string
  category: string
  connected: boolean
  resource: ResourceKind
  endpoint: string
  details?: Array<{ label: string; value: string; href?: string }>
  listing?: {
    description: string
    model: string
    kind: string
    pricing: string[]
    asset: string
    network: string
    registeredVia: 'hcs' | 'configured' | 'gateway'
    announcedAt?: string
    authorizedAgents: string[]
  }
}

export interface NotificationSettings {
  nearingBudget: boolean
  expiration: boolean
  paymentBlocked: boolean
  childCreated: boolean
}

export interface AgentDraft {
  name: string
  description: string
  parentId: string
  authority: number
  resources: ResourceKind[]
  limits: Record<string, number | undefined>
  provider: string
  instanceTypes: string[]
  maxHourlyCost: number
  expires: boolean
  expiresDate: string
  expiresTime: string
  onExpiry: 'revoke' | 'freeze'
  policyId?: string
}

export interface PaymentDecision {
  approved: boolean
  reason?: string
  limitLabel?: string
  limitValue?: number
  policyId?: string
  event: ActivityEvent
}
