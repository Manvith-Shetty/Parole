import { config } from '../config'
import type {
  PolicyDecision,
  Receipt,
  Refusal,
  RevokeMandateRequest,
  SeedMandateRequest,
  ServiceManifest,
} from './types'

const BASE = config.gatewayUrl

export class ApiError extends Error {
  status: number
  constructor(status: number, message: string) {
    super(message)
    this.status = status
  }
}

async function json<T>(response: Response): Promise<T> {
  const text = await response.text()
  if (!response.ok) {
    let message = text
    try {
      const body = JSON.parse(text) as { error?: string }
      if (body.error) message = body.error
    } catch {
    }
    throw new ApiError(response.status, message || response.statusText)
  }
  return text ? (JSON.parse(text) as T) : (undefined as T)
}

export function getManifest(): Promise<ServiceManifest> {
  return fetch(`${BASE}/.well-known/x402`).then(json<ServiceManifest>)
}

export function getReceipts(): Promise<Receipt[]> {
  return fetch(`${BASE}/v1/receipts`).then(json<Receipt[]>)
}

export function getRefusals(): Promise<Refusal[]> {
  return fetch(`${BASE}/v1/refusals`).then(json<Refusal[]>)
}

export function authorize(body: {
  agent: string
  amount: number
  service?: string
  asset?: string
}): Promise<PolicyDecision> {
  return fetch(`${BASE}/v1/authorize`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  }).then(json<PolicyDecision>)
}

export function seedMandate(body: SeedMandateRequest): Promise<{ seeded: string }> {
  return fetch(`${BASE}/v1/mandate/seed`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  }).then(json<{ seeded: string }>)
}

export function revokeMandate(body: RevokeMandateRequest): Promise<{ revoked: string }> {
  return fetch(`${BASE}/v1/mandate/revoke`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  }).then(json<{ revoked: string }>)
}

export function hashscanTx(network: string, transaction: string): string {
  const net = network.includes('mainnet') ? 'mainnet' : 'testnet'
  return `${config.hashscanBaseUrl}/${net}/transaction/${transaction}`
}

export function hashscanTopic(network: string, topic: string): string {
  const net = network.includes('mainnet') ? 'mainnet' : 'testnet'
  return `${config.hashscanBaseUrl}/${net}/topic/${topic}`
}
