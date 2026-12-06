import { config } from '../config'
import type { ComputeEvent, QuarantineMessage, Receipt, Refusal, ServiceAnnouncement } from '../gateway/types'

export const HBAR_DECIMALS = 8

export type TopicEntry =
  | { kind: 'receipt'; sequence: number; consensusAt: string; body: Receipt }
  | { kind: 'refusal'; sequence: number; consensusAt: string; body: Refusal }
  | { kind: 'announce'; sequence: number; consensusAt: string; body: ServiceAnnouncement }
  | { kind: 'teardown'; sequence: number; consensusAt: string; body: ComputeEvent }
  | { kind: 'quarantine'; sequence: number; consensusAt: string; body: QuarantineMessage }

interface MirrorMessage {
  consensus_timestamp: string
  sequence_number: number
  message: string
}

async function mirror<T>(path: string): Promise<T> {
  const response = await fetch(`${config.mirrorUrl}${path}`)
  if (!response.ok) throw new Error(`Mirror node ${response.status} for ${path}`)
  return (await response.json()) as T
}

function decodeBase64Json(base64: string): unknown {
  const bytes = Uint8Array.from(atob(base64), (c) => c.charCodeAt(0))
  return JSON.parse(new TextDecoder().decode(bytes))
}

function consensusToIso(timestamp: string): string {
  const [seconds, nanos = '0'] = timestamp.split('.')
  return new Date(Number(seconds) * 1000 + Math.floor(Number(nanos.padEnd(9, '0')) / 1e6)).toISOString()
}

export async function readTopic(topicId: string, maxPages = 5): Promise<TopicEntry[]> {
  const out: TopicEntry[] = []
  let path: string | null = `/api/v1/topics/${topicId}/messages?limit=100&order=desc`
  for (let page = 0; path && page < maxPages; page++) {
    const data: { messages: MirrorMessage[]; links?: { next?: string | null } } = await mirror(path)
    for (const m of data.messages) {
      let body: unknown
      try {
        body = decodeBase64Json(m.message)
      } catch {
        continue
      }
      if (!body || typeof body !== 'object') continue
      const raw = (body as { kind?: unknown }).kind
      const kind = typeof raw === 'string' ? raw.replace(/^leash\./, 'parole.') : ''
      const base = { sequence: m.sequence_number, consensusAt: consensusToIso(m.consensus_timestamp) }
      if (kind.startsWith('x402.') && kind.includes('settlement')) {
        out.push({ ...base, kind: 'receipt', body: body as Receipt })
      } else if (kind.startsWith('parole.mandate.refusal')) {
        out.push({ ...base, kind: 'refusal', body: body as Refusal })
      } else if (kind.startsWith('parole.service.announce')) {
        out.push({ ...base, kind: 'announce', body: body as ServiceAnnouncement })
      } else if (kind.startsWith('parole.compute.teardown')) {
        out.push({ ...base, kind: 'teardown', body: body as ComputeEvent })
      } else if (kind.startsWith('parole.quarantine') && typeof (body as QuarantineMessage).agent === 'string') {
        out.push({ ...base, kind: 'quarantine', body: body as QuarantineMessage })
      }
    }
    path = data.links?.next ?? null
  }
  return out
}

export interface PayerAccount {
  id: string
  hbar: number
  token?: number
  associated: boolean
  autoAssociates: boolean
}

export async function readAccount(id: string): Promise<PayerAccount> {
  const [account, tokens] = await Promise.all([
    mirror<{ balance: { balance: number }; max_automatic_token_associations?: number }>(
      `/api/v1/accounts/${id}`,
    ),
    mirror<{ tokens: Array<{ token_id: string; balance: number }> }>(
      `/api/v1/accounts/${id}/tokens?token.id=${config.assetTokenId}`,
    ).catch(() => ({ tokens: [] })),
  ])
  const holding = tokens.tokens.find((t) => t.token_id === config.assetTokenId)
  return {
    id,
    hbar: account.balance.balance / 10 ** HBAR_DECIMALS,
    token: holding ? holding.balance / 10 ** config.assetDecimals : undefined,
    associated: Boolean(holding),
    autoAssociates:
      account.max_automatic_token_associations === -1 ||
      (account.max_automatic_token_associations ?? 0) > 0,
  }
}
