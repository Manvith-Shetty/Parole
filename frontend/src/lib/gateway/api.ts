import { config } from '../config'
import type { PolicyDecision, Receipt, Refusal, ServiceManifest, SpentReport } from './types'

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
      message = (JSON.parse(text) as { error?: string }).error ?? text
    } catch {
      message = text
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

export function getSpent(): Promise<SpentReport> {
  return fetch(`${BASE}/v1/spent`).then(json<SpentReport>)
}
