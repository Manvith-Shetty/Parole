import { config } from '../config'
import type { AgentHederaAccount } from '../types'

export interface AgentAccountEntry extends AgentHederaAccount {
  agent: string
}

const ACCOUNT_ID = /^\d+\.\d+\.\d+$/
const EVM = /^0x[0-9a-fA-F]{40}$/
const HEDERA_TX = /^\d+\.\d+\.\d+[@-]\d+[.-]\d+$/
const HASHSCAN = /^https:\/\/hashscan\.io\/(testnet|mainnet)\/account\/\d+\.\d+\.\d+$/

const CONTAINER_KEYS = ['agent_accounts', 'agentAccounts', 'accounts', 'agents']

function record(value: unknown): Record<string, unknown> | undefined {
  return value && typeof value === 'object' && !Array.isArray(value) ? (value as Record<string, unknown>) : undefined
}

function pick(source: Record<string, unknown>, ...keys: string[]): unknown {
  for (const key of keys) if (source[key] !== undefined && source[key] !== null) return source[key]
  return undefined
}

function text(value: unknown): string | undefined {
  return typeof value === 'string' && value.trim() ? value.trim() : undefined
}

export function accountId(value: unknown): string | undefined {
  const id = text(value)
  return id && ACCOUNT_ID.test(id) ? id : undefined
}

function hashscanLink(value: unknown): string | undefined {
  const url = text(value)
  return url && HASHSCAN.test(url) ? url : undefined
}

export function hederaTx(value: unknown): string | undefined {
  const id = text(value)
  return id && HEDERA_TX.test(id) ? id : undefined
}

export function baseUnits(value: unknown, decimals: number = config.assetDecimals): number | undefined {
  if (typeof value === 'number') {
    if (!Number.isFinite(value) || value < 0) return undefined
    return Number.isInteger(value) ? value / 10 ** decimals : value
  }
  const raw = text(value)
  if (!raw) return undefined
  if (/^\d+$/.test(raw)) return Number(raw) / 10 ** decimals
  if (/^\d*\.\d+$/.test(raw)) return Number(raw)
  return undefined
}

function quarantineAllowance(cap?: number, left?: number): number | undefined {
  if (cap === undefined) return undefined
  return left !== undefined && left < cap ? left : cap
}

function entryOf(value: unknown, fallbackAgent?: string): AgentAccountEntry | undefined {
  const source = record(value)
  if (!source) return undefined
  const agent = text(pick(source, 'agent', 'name', 'ens')) ?? fallbackAgent
  if (!agent) return undefined
  const evm = text(pick(source, 'evmAddress', 'evm_address', 'evm'))
  const budget = baseUnits(pick(source, 'budget'))
  const pulled = baseUnits(pick(source, 'pulled'))
  const scale = 10 ** config.assetDecimals
  const left = budget !== undefined ? Math.max(0, Math.round((budget - (pulled ?? 0)) * scale) / scale) : undefined
  return {
    agent,
    accountId: accountId(pick(source, 'accountId', 'account_id', 'account')),
    evmAddress: evm && EVM.test(evm) ? evm : undefined,
    treasury: accountId(pick(source, 'treasury', 'treasury_account', 'treasuryAccount')),
    usdcBalance: baseUnits(pick(source, 'usdcBalance', 'usdc_balance', 'balance')),
    allowance: baseUnits(pick(source, 'allowance', 'current_allowance', 'currentAllowance')),
    normalAllowance: baseUnits(pick(source, 'normalAllowance', 'normal_allowance')) ?? left,
    quarantineAllowance: quarantineAllowance(baseUnits(pick(source, 'quarantineAllowance', 'quarantine_allowance', 'quarantineCap', 'quarantine_cap')), left),
    status: text(pick(source, 'status')),
    quarantined: typeof source.quarantined === 'boolean' ? source.quarantined : undefined,
    hashscan: hashscanLink(pick(source, 'hashscan')),
    error: text(pick(source, 'error')),
  }
}

function listOf(container: unknown): AgentAccountEntry[] {
  if (Array.isArray(container)) {
    return container.map((item) => entryOf(item)).filter((e): e is AgentAccountEntry => Boolean(e))
  }
  const map = record(container)
  if (!map) return []
  return Object.entries(map)
    .map(([name, item]) => entryOf(item, name))
    .filter((e): e is AgentAccountEntry => Boolean(e?.accountId || e?.evmAddress || e?.status))
}

export function parseAgentAccounts(wallets: unknown): AgentAccountEntry[] {
  const root = record(wallets)
  if (!root) return []
  const scopes = [record(root.agent_accounts), record(root.agentAccounts), root, record(root.hedera)].filter(
    (s): s is Record<string, unknown> => Boolean(s),
  )
  for (const scope of scopes) {
    for (const key of CONTAINER_KEYS) {
      const found = listOf(scope[key])
      if (found.length) return found
    }
  }
  return []
}

export function treasuryOf(wallets: unknown): string | undefined {
  const root = record(wallets)
  if (!root) return undefined
  const nested = record(root.agent_accounts) ?? record(root.agentAccounts)
  const treasury = nested?.treasury ?? root.treasury
  return (
    accountId(record(treasury)?.account_id) ??
    accountId(record(treasury)?.accountId) ??
    accountId(treasury) ??
    accountId(record(root.hedera)?.account_id)
  )
}

export function accountsMode(wallets: unknown): 'on' | 'off' | undefined {
  const root = record(wallets)
  const nested = root ? (record(root.agent_accounts) ?? record(root.agentAccounts)) : undefined
  const mode = text(nested?.mode) ?? text(root?.agent_accounts)
  return mode === 'on' || mode === 'off' ? mode : undefined
}

export function accountsToken(wallets: unknown): string | undefined {
  const root = record(wallets)
  const nested = root ? (record(root.agent_accounts) ?? record(root.agentAccounts)) : undefined
  return accountId(nested?.token)
}

export function accountsNetwork(wallets: unknown): 'testnet' | 'mainnet' | undefined {
  const root = record(wallets)
  const nested = root ? (record(root.agent_accounts) ?? record(root.agentAccounts)) : undefined
  const network = text(nested?.network) ?? text(record(root?.hedera)?.network)
  if (!network) return undefined
  return network.includes('mainnet') ? 'mainnet' : 'testnet'
}

export type AccountTone = 'authority' | 'delegated' | 'warn' | 'blocked' | 'neutral'

const STATUS_TEXT: Record<string, { label: string; tone: AccountTone }> = {
  ready: { label: 'ready', tone: 'authority' },
  active: { label: 'ready', tone: 'authority' },
  quarantined: { label: 'quarantined', tone: 'warn' },
  unfunded: { label: 'not opened yet', tone: 'warn' },
  waiting: { label: 'waiting for the treasury', tone: 'warn' },
  opening: { label: 'opening', tone: 'delegated' },
  no_budget: { label: 'no budget record', tone: 'warn' },
  no_hbar: { label: 'waiting for HBAR', tone: 'warn' },
  creating: { label: 'creating', tone: 'delegated' },
  activating: { label: 'activating', tone: 'delegated' },
  unassociated: { label: 'not open to USDC', tone: 'warn' },
  not_associated: { label: 'not open to USDC', tone: 'warn' },
  associating: { label: 'opening to USDC', tone: 'delegated' },
  no_allowance: { label: 'no allowance', tone: 'warn' },
  error: { label: 'error', tone: 'blocked' },
  off: { label: 'off', tone: 'neutral' },
}

export function accountStatus(status?: string, error?: string): { label: string; tone: AccountTone } | undefined {
  if (!status) return error ? { label: 'error', tone: 'blocked' } : undefined
  return STATUS_TEXT[status.toLowerCase()] ?? { label: status.replace(/_/g, ' '), tone: 'neutral' }
}

export function usdc(value: number): string {
  const digits = value !== 0 && Math.abs(value) < 1 ? Math.min(config.assetDecimals, 6) : 2
  return `${value.toLocaleString('en-US', { minimumFractionDigits: Math.min(digits, 2), maximumFractionDigits: digits })} ${config.assetSymbol}`
}
