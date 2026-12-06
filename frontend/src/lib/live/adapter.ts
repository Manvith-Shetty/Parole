import { config, etherscanUrl, hashscanUrl, liveHederaNetwork, NETWORK_LABEL, roundAsset } from '../config'
import type { QuarantineMessage, Receipt, Refusal, ServiceManifest, SpentReport } from '../gateway/types'
import type {
  ActivityEvent,
  Agent,
  AgentHederaAccount,
  AgentStatus,
  Network,
  ParoleDate,
  Policy,
  ResourceKind,
  Service,
} from '../types'
import { RESOURCES as RESOURCE_LIST } from '../utils'
import type { EnsNode, EnsSnapshot } from './ens'
import { accountId, baseUnits, hederaTx, type AgentAccountEntry } from './agentAccounts'
import { HBAR_DECIMALS, type PayerAccount, type TokenAllowance, type TopicEntry } from './hedera'
import type { ProviderEntry, RunnerInfo } from './runner'

export type SourceKey = 'ens' | 'hcs' | 'gateway' | 'payer'

export interface LiveSnapshot {
  ens?: EnsSnapshot
  scanErrors: string[]
  spent?: SpentReport
  runner?: RunnerInfo
  topic: TopicEntry[]
  topicId?: string
  gatewayReceipts: Receipt[]
  gatewayRefusals: Refusal[]
  manifest?: ServiceManifest
  payer?: PayerAccount
  providers?: ProviderEntry[]
  agentAccounts?: AgentAccountEntry[]
  agentAccountsMode?: 'on' | 'off'
  treasury?: string
  treasuryAllowances?: TokenAllowance[]
  errors: Partial<Record<SourceKey, string>>
  fetchedAt: number
}

export interface LiveModel {
  agents: Agent[]
  events: ActivityEvent[]
  policies: Policy[]
  services: Service[]
  nodes: Record<string, EnsNode>
  warnings: string[]
}

interface AssetInfo {
  id: string
  symbol: string
  decimals: number
}

const RESOURCES: ResourceKind[] = RESOURCE_LIST.map((r) => r.id)

const TREE_ASSET: AssetInfo = {
  id: config.assetTokenId,
  symbol: config.assetSymbol,
  decimals: config.assetDecimals,
}

function assetFor(id: string, manifest?: ServiceManifest): AssetInfo {
  if (id === TREE_ASSET.id) return TREE_ASSET
  if (manifest && manifest.asset.id === id) return manifest.asset
  if (id === '0.0.0') return { id, symbol: 'HBAR', decimals: HBAR_DECIMALS }
  return { id, symbol: id, decimals: 0 }
}

const units = (atomic: bigint | number, decimals = TREE_ASSET.decimals) =>
  Number(atomic) / 10 ** decimals

const shortAddress = (a: string) => `${a.slice(0, 6)}…${a.slice(-4)}`

function hederaNetwork(network: string): Network {
  return network.includes('mainnet') ? 'hedera-mainnet' : 'hedera-testnet'
}

function mergeReceipts(snapshot: LiveSnapshot) {
  const out = new Map<string, { receipt: Receipt; source: 'hcs' | 'gateway'; at: string; sequence?: number }>()
  for (const entry of snapshot.topic) {
    if (entry.kind !== 'receipt') continue
    const key = entry.body.transaction_id || entry.body.quote_id
    out.set(key, {
      receipt: entry.body,
      source: 'hcs',
      at: entry.body.settled_at || entry.consensusAt,
      sequence: entry.sequence,
    })
  }
  for (const receipt of snapshot.gatewayReceipts) {
    const key = receipt.transaction_id || receipt.quote_id
    if (!out.has(key)) out.set(key, { receipt, source: 'gateway', at: receipt.settled_at })
  }
  return [...out.values()]
}

function mergeRefusals(snapshot: LiveSnapshot) {
  const out = new Map<string, { refusal: Refusal; source: 'hcs' | 'gateway'; sequence?: number }>()
  for (const entry of snapshot.topic) {
    if (entry.kind === 'refusal')
      out.set(entry.body.quote_id, { refusal: entry.body, source: 'hcs', sequence: entry.sequence })
  }
  for (const refusal of snapshot.gatewayRefusals) {
    if (!out.has(refusal.quote_id)) out.set(refusal.quote_id, { refusal, source: 'gateway' })
  }
  return [...out.values()]
}

const VIOLATION_LABEL: Record<string, string> = {
  expired: 'Authority expired or revoked',
  quarantined: 'Agent is quarantined after reading untrusted text',
  unavailable: "The agent's mandate couldn't be read",
  over_rate: 'Request exceeds the per-minute rate',
  not_signed: "The request isn't signed by the agent's key",
  over_budget: 'Request exceeds the authority',
  insufficient_authority: 'Request exceeds remaining authority',
  over_per_call_limit: 'Request exceeds the per-request limit',
  service_not_permitted: 'Service not permitted by policy',
  asset_not_permitted: 'Asset not permitted by policy',
  unresolvable: 'Agent is not registered in the tree',
}

function text(value: unknown): string | undefined {
  return typeof value === 'string' && value ? value : undefined
}

function scheduleIdOf(value: unknown): string | undefined {
  const id = text(value)
  return id && /^\d+\.\d+\.\d+$/.test(id) ? id : undefined
}

function isoTime(value: unknown): string | undefined {
  const raw = text(value)
  if (!raw) return undefined
  const ms = Date.parse(raw)
  return Number.isNaN(ms) ? undefined : new Date(ms).toISOString()
}

export function adapt(snapshot: LiveSnapshot): LiveModel {
  const warnings: string[] = []
  const manifest = snapshot.manifest
  const nodes = snapshot.ens?.nodes ?? []
  const nodeByName: Record<string, EnsNode> = Object.fromEntries(nodes.map((n) => [n.name, n]))

  if (manifest && manifest.asset.id !== TREE_ASSET.id) {
    warnings.push(
      `The gateway settles in ${manifest.asset.symbol}, but budgets are read as ${TREE_ASSET.symbol}. Set PAYMENT_ASSET=usdc on the gateway — ${manifest.asset.symbol} payments are listed but not counted toward spend.`,
    )
  }
  const payer = snapshot.payer
  if (payer && !(payer.token && payer.token > 0)) {
    warnings.push(
      !payer.associated && !payer.autoAssociates
        ? `The shared payer ${payer.id} isn't associated with ${TREE_ASSET.symbol} (${TREE_ASSET.id}). Associate it, then fund it — until then every payment from it fails.`
        : `The shared payer ${payer.id} holds no ${TREE_ASSET.symbol} yet, so every payment from it fails. Send it ${TREE_ASSET.symbol} (${TREE_ASSET.id}) — ${payer.associated ? 'it is already associated' : 'it associates automatically on first receipt'}.`,
    )
  }

  const events: ActivityEvent[] = []
  const hcsSpend = new Map<string, number>()

  for (const { receipt, source, at, sequence } of mergeReceipts(snapshot)) {
    const asset = assetFor(receipt.asset, manifest)
    const counted = asset.id === TREE_ASSET.id
    const path = receipt.mandate_path ?? []
    const leaf = path.at(-1)?.name ?? 'Unattributed'
    const amount = units(receipt.amount, asset.decimals)
    if (counted && nodeByName[leaf]) hcsSpend.set(leaf, (hcsSpend.get(leaf) ?? 0) + amount)

    events.push({
      id: `rcpt_${receipt.transaction_id || receipt.quote_id}`,
      kind: 'payment.approved',
      agentId: leaf,
      amount,
      assetSymbol: counted ? undefined : asset.symbol,
      counted,
      service: receipt.provider,
      timestamp: at,
      txId: receipt.transaction_id,
      explorerUrl: receipt.transaction_id ? hashscanUrl('transaction', receipt.transaction_id) : undefined,
      explorerLabel: 'HashScan',
      network: hederaNetwork(receipt.network),
      mandatePath: path.map((hop) => ({
        name: hop.name,
        budget: units(hop.budget, asset.decimals),
        expiresAt: hop.expires_at,
      })),
      payer: receipt.payer,
      source,
      hcsSequence: sequence,
      category: receipt.service,
      resource: receipt.resource,
    })
  }

  for (const { refusal, source, sequence } of mergeRefusals(snapshot)) {
    const asset = assetFor(refusal.asset, manifest)
    events.push({
      id: `rfsl_${refusal.quote_id}`,
      kind: 'payment.blocked',
      agentId: refusal.agent,
      amount: units(refusal.amount, asset.decimals),
      assetSymbol: asset.id === TREE_ASSET.id ? undefined : asset.symbol,
      counted: false,
      service: refusal.provider,
      reason: VIOLATION_LABEL[refusal.violation] ?? refusal.reason,
      blockedBy: refusal.blocked_by,
      policyLimit: refusal.limit != null ? units(refusal.limit, asset.decimals) : undefined,
      timestamp: refusal.refused_at,
      network: hederaNetwork(refusal.network),
      source,
      hcsSequence: sequence,
      category: refusal.service,
    })
  }

  const TEARDOWN_REASON: Record<string, string> = {
    expired: 'its prepaid time ran out',
    revoked: "its agent's authority was revoked",
    stopped: 'the owner stopped it',
  }
  for (const entry of snapshot.topic) {
    if (entry.kind !== 'teardown') continue
    const t = entry.body
    events.push({
      id: `tdwn_${t.resource}_${entry.sequence}`,
      kind: 'compute.stopped',
      agentId: t.agent,
      service: t.provider,
      resource: t.resource,
      reason: TEARDOWN_REASON[t.reason] ?? t.reason,
      timestamp: t.at || entry.consensusAt,
      network: liveHederaNetwork,
      source: 'hcs',
      hcsSequence: entry.sequence,
    })
  }

  const scheduleByRelease = new Map<string, string>()
  for (const entry of snapshot.topic) {
    if (entry.kind !== 'quarantine') continue
    const releaseId = text(entry.body.release_id)
    const schedule = scheduleIdOf(entry.body.release_schedule)
    if (releaseId && schedule) scheduleByRelease.set(releaseId, schedule)
  }

  for (const entry of snapshot.topic) {
    if (entry.kind !== 'release') continue
    const r = entry.body
    const releaseId = text(r.release_id)
    events.push({
      id: `rlse_${entry.sequence}`,
      kind: 'agent.released',
      agentId: r.agent,
      reason: text(r.reason),
      timestamp: entry.consensusAt,
      scheduleId: releaseId ? scheduleByRelease.get(releaseId) : undefined,
      network: liveHederaNetwork,
      source: 'hcs',
      hcsSequence: entry.sequence,
    })
  }

  type AllowanceSeen = { sequence: number; amount?: number; because?: string; account?: string; treasury?: string; tx?: string }
  const allowanceSeen = new Map<string, { latest?: AllowanceSeen; normal?: AllowanceSeen; quarantined?: AllowanceSeen }>()
  for (const entry of snapshot.topic) {
    if (entry.kind !== 'allowance') continue
    const a = entry.body
    const token = text(a.token)
    const inTreeAsset = !token || token === TREE_ASSET.id
    const amount = baseUnits(a.allowance, inTreeAsset ? TREE_ASSET.decimals : 0)
    const because = text(a.because)
    const tx = hederaTx(a.tx)
    const account = accountId(a.account)
    const treasury = accountId(a.treasury)
    events.push({
      id: `alwn_${entry.sequence}`,
      kind: 'allowance.set',
      agentId: a.agent,
      amount,
      assetSymbol: inTreeAsset ? undefined : token,
      counted: false,
      reason: because,
      timestamp: isoTime(a.at) ?? entry.consensusAt,
      txId: tx,
      explorerUrl: tx ? hashscanUrl('transaction', tx) : undefined,
      explorerLabel: tx ? 'HashScan' : undefined,
      network: liveHederaNetwork,
      hederaAccount: account,
      treasury,
      source: 'hcs',
      hcsSequence: entry.sequence,
    })
    if (!inTreeAsset) continue
    const seen: AllowanceSeen = { sequence: entry.sequence, amount, because, account, treasury, tx }
    const slot = allowanceSeen.get(a.agent) ?? {}
    const newer = (prior?: AllowanceSeen) => !prior || prior.sequence < seen.sequence
    if (newer(slot.latest)) slot.latest = seen
    if (because === 'quarantined') {
      if (newer(slot.quarantined)) slot.quarantined = seen
    } else if (amount !== undefined && newer(slot.normal)) {
      slot.normal = seen
    }
    allowanceSeen.set(a.agent, slot)
  }

  for (const entry of snapshot.topic) {
    if (entry.kind !== 'quarantine') continue
    const q = entry.body
    const reason = text(q.reason)
    const because = text(q.because)
    const proof = text(q.proof)
    const txProof = q.mode === 'ens' && proof && /^0x[0-9a-fA-F]{64}$/.test(proof) ? proof : undefined
    const why = reason ? `${reason}${because ? ` (${because})` : ''}` : because
    events.push({
      id: `qrnt_${entry.sequence}`,
      kind: q.quarantined === true ? 'agent.quarantined' : 'agent.cleared',
      agentId: q.agent,
      reason: why,
      timestamp: isoTime(q.at) ?? entry.consensusAt,
      txId: txProof,
      explorerUrl: txProof ? etherscanUrl('tx', txProof) : undefined,
      explorerLabel: txProof ? config.ensNetworkLabel : undefined,
      proofLabel: txProof ? undefined : proof,
      scheduleId: scheduleIdOf(q.release_schedule),
      network: txProof ? 'ethereum' : liveHederaNetwork,
      source: 'hcs',
      hcsSequence: entry.sequence,
    })
  }

  for (const e of snapshot.ens?.events ?? []) {
    const node = nodeByName[e.name]
    const base = {
      timestamp: new Date(e.timestamp ?? Date.now()).toISOString(),
      txId: e.txHash,
      explorerUrl: etherscanUrl('tx', e.txHash),
      explorerLabel: config.ensNetworkLabel,
      network: 'ethereum' as Network,
      source: 'ens' as const,
    }
    if (e.kind === 'registered') {
      events.push({
        ...base,
        id: `ens_${e.txHash}_${e.logIndex}`,
        kind: 'authority.delegated',
        agentId: node?.owner ? shortAddress(node.owner) : 'Account owner',
        targetAgentId: e.name,
        amount: node?.records ? units(node.records.budget) : undefined,
      })
    } else if (e.kind === 'minted' && e.parent) {
      events.push({
        ...base,
        id: `ens_${e.txHash}_${e.logIndex}_created`,
        kind: 'agent.created',
        agentId: e.parent,
        targetAgentId: e.name,
      })
      events.push({
        ...base,
        id: `ens_${e.txHash}_${e.logIndex}_delegated`,
        kind: 'authority.delegated',
        agentId: e.parent,
        targetAgentId: e.name,
        amount: e.budget !== undefined ? units(e.budget) : undefined,
      })
    } else if (e.kind === 'unregistered') {
      events.push({
        ...base,
        id: `ens_${e.txHash}_${e.logIndex}`,
        kind: 'agent.revoked',
        agentId: e.name,
        reason: 'Unregistered on-chain — every descendant is blocked by the same transaction',
      })
    } else if (e.kind === 'renewed') {
      events.push({
        ...base,
        id: `ens_${e.txHash}_${e.logIndex}`,
        kind: 'agent.renewed',
        agentId: e.name,
        reason:
          e.expiry !== undefined
            ? `${e.name}'s authority renewed until ${new Date(Number(e.expiry) * 1000).toLocaleDateString()}`
            : undefined,
      })
    }
  }

  events.sort((a, b) => new Date(b.timestamp).getTime() - new Date(a.timestamp).getTime())

  const statusOf = (node: EnsNode): AgentStatus => {
    if (node.status === 'revoked') return 'revoked'
    if (node.status === 'expired') return 'expired'
    for (let p = node.parent; p; p = nodeByName[p]?.parent) {
      const ancestor = nodeByName[p]
      if (ancestor && ancestor.status !== 'active') return 'suspended'
    }
    return 'active'
  }

  const spentReport = snapshot.spent
  const ledgerSpend = spentReport && spentReport.asset.id === TREE_ASSET.id ? spentReport : undefined
  if (spentReport && !ledgerSpend) {
    warnings.push(
      `The gateway counts spend in ${spentReport.asset.symbol} (${spentReport.asset.id}), but this page reads budgets as ${TREE_ASSET.symbol} (${TREE_ASSET.id}). Spend shown here comes from HCS receipts instead.`,
    )
  } else if (!spentReport && config.gatewayEnabled && nodes.length > 0) {
    warnings.push(
      "The gateway's spend ledger (GET /v1/spent) didn't answer, so spend is summed from the most recent HCS receipts and may be low.",
    )
  }
  const subtreeSpent = (name: string) => units(ledgerSpend?.total[name] ?? 0, ledgerSpend?.asset.decimals)
  const ownSpent = (node: EnsNode): number => {
    if (!ledgerSpend) return roundAsset(hcsSpend.get(node.name) ?? 0)
    const children = nodes.filter((n) => n.parent === node.name)
    return roundAsset(Math.max(0, subtreeSpent(node.name) - children.reduce((sum, c) => sum + subtreeSpent(c.name), 0)))
  }

  const quarantineOf = (node: EnsNode): { reason: string; by: string } | undefined => {
    const chain: EnsNode[] = []
    for (let n: EnsNode | undefined = node; n; n = n.parent ? nodeByName[n.parent] : undefined) chain.unshift(n)
    for (const n of chain) {
      if (n.records?.quarantined) return { reason: n.records.quarantined, by: n.name }
    }
    return undefined
  }

  const latestQuarantine = new Map<string, { sequence: number; body: QuarantineMessage }>()
  for (const entry of snapshot.topic) {
    if (entry.kind !== 'quarantine') continue
    const seen = latestQuarantine.get(entry.body.agent)
    if (!seen || entry.sequence > seen.sequence) latestQuarantine.set(entry.body.agent, entry)
  }
  const paroleOf = (quarantine?: { reason: string; by: string }): ParoleDate | undefined => {
    if (!quarantine) return undefined
    const q = latestQuarantine.get(quarantine.by)?.body
    const releaseAt = isoTime(q?.release_at)
    if (!q || q.quarantined !== true || !releaseAt) return undefined
    if (text(q.reason)?.trim() !== quarantine.reason.trim()) return undefined
    return {
      reason: quarantine.reason,
      releaseAt,
      scheduleId: scheduleIdOf(q.release_schedule),
      releaseId: text(q.release_id),
      by: quarantine.by,
    }
  }

  const runnerAccounts = new Map((snapshot.agentAccounts ?? []).map((a) => [a.agent, a]))
  const ledgerAllowance = (spender?: string): number | undefined =>
    spender
      ? snapshot.treasuryAllowances?.find((a) => a.spender === spender && a.tokenId === TREE_ASSET.id)?.amount
      : undefined
  const hederaOf = (node: EnsNode, quarantined: boolean): AgentHederaAccount | undefined => {
    if (snapshot.agentAccountsMode === 'off') return undefined
    const fromRunner = runnerAccounts.get(node.name)
    const seen = allowanceSeen.get(node.name)
    if (!fromRunner && !seen) return undefined
    const account = fromRunner?.accountId ?? seen?.latest?.account
    const current = ledgerAllowance(account) ?? fromRunner?.allowance ?? seen?.latest?.amount
    return {
      accountId: account,
      evmAddress: fromRunner?.evmAddress,
      treasury: fromRunner?.treasury ?? snapshot.treasury ?? seen?.latest?.treasury,
      usdcBalance: fromRunner?.usdcBalance,
      allowance: current,
      normalAllowance: fromRunner?.normalAllowance ?? (quarantined ? seen?.normal?.amount : current),
      quarantineAllowance: fromRunner?.quarantineAllowance ?? (quarantined ? current : seen?.quarantined?.amount),
      status: fromRunner?.status,
      error: fromRunner?.error,
      allowanceTx: seen?.latest?.tx,
      allowanceBecause: seen?.latest?.because,
      quarantined,
      hashscan: fromRunner?.hashscan,
    }
  }

  const agents: Agent[] = nodes.map((node) => {
    const records = node.records
    const budget = records?.budget ?? node.mintBudget ?? 0n
    const services = records?.allowedServices ?? []
    const maxPerCall = units(records?.maxPerCall ?? budget)
    const quarantine = quarantineOf(node)
    const description = node.transferable
      ? `Transferable ENSv2 subname on ${config.ensNetworkLabel}`
      : `Non-transferable ENSv2 subname on ${config.ensNetworkLabel}`
    return {
      id: node.name,
      name: node.name,
      description,
      parentId: node.parent,
      children: nodes.filter((n) => n.parent === node.name).map((n) => n.name),
      authority: units(budget),
      spent: ownSpent(node),
      status: statusOf(node),
      createdAt: new Date(node.createdAt ?? Date.now()).toISOString(),
      expiresAt: node.expiresAt ? new Date(node.expiresAt).toISOString() : undefined,
      onExpiry: 'revoke',
      permissions: RESOURCES.map((resource) => ({
        resource,
        allowed: services.includes(resource),
        limits: services.includes(resource) ? { transaction: maxPerCall } : undefined,
      })),
      policyId: `ens:${node.name}`,
      account: node.owner ?? '',
      agentContext: { ensName: node.name, value: records?.agentContext },
      parole: paroleOf(quarantine),
      hedera: hederaOf(node, runnerAccounts.get(node.name)?.quarantined ?? quarantine?.by === node.name),
      mandate: {
        name: node.name,
        label: node.label,
        registry: node.registry,
        subregistry: node.subregistry,
        resolver: node.resolver,
        maxPerCall,
        ratePerMinute: units(records?.ratePerMinute ?? 0n),
        allowedServices: services,
        allowedAssets: records?.allowedAssets ?? [],
        swapBudget: records?.swapBudget !== undefined ? units(records.swapBudget) : undefined,
        swapMaxPerCall: records?.swapMaxPerCall !== undefined ? units(records.swapMaxPerCall) : undefined,
        quarantined: quarantine?.reason,
        quarantinedBy: quarantine?.by,
        quarantineAllows: records?.quarantineAllows ?? [],
        quarantineMaxPerCall: units(records?.quarantineMaxPerCall ?? 0n),
        quarantineSwapMaxPerCall:
          records?.quarantineSwapMaxPerCall !== undefined ? units(records.quarantineSwapMaxPerCall) : undefined,
        signer: records?.signer,
        canParent: node.bound && Boolean(node.subregistry) && node.status === 'active',
        createdTx: node.createdTx,
        recordsError: node.recordsError,
        mintSource: node.mintSource,
        locked: node.locked,
        transferable: node.transferable,
      },
    }
  })

  const policies: Policy[] = agents.map((agent) => ({
    id: `ens:${agent.id}`,
    name: agent.name,
    description: 'ENS text records',
    active: agent.status === 'active',
    maxTransaction: agent.mandate!.maxPerCall,
    dailyLimit: 0,
    monthlyLimit: 0,
    services: agent.mandate!.allowedServices.filter((s): s is ResourceKind =>
      RESOURCES.includes(s as ResourceKind),
    ),
    providers: [],
    live: {
      budget: agent.authority,
      maxPerCall: agent.mandate!.maxPerCall,
      ratePerMinute: agent.mandate!.ratePerMinute,
      allowedServices: agent.mandate!.allowedServices,
      allowedAssets: agent.mandate!.allowedAssets,
      swapBudget: agent.mandate!.swapBudget,
      swapMaxPerCall: agent.mandate!.swapMaxPerCall,
      quarantined: agent.mandate!.quarantined,
      quarantinedBy: agent.mandate!.quarantinedBy,
      quarantineAllows: agent.mandate!.quarantineAllows,
      quarantineMaxPerCall: agent.mandate!.quarantineMaxPerCall,
      quarantineSwapMaxPerCall: agent.mandate!.quarantineSwapMaxPerCall,
      resolver: agent.mandate!.resolver,
    },
  }))

  type Listing = {
    provider: string
    model: string
    category: string
    description: string
    base_url: string
    network: string
    asset: { symbol: string; decimals: number }
    pricing: { per_1k_input: number; per_1k_output: number; minimum: number }
    pay_to?: string
    facilitator?: string
    connected: boolean
    registeredVia: 'hcs' | 'configured' | 'gateway'
    announcedAt?: string
    compute?: { per_minute: number; max_minutes?: number; images?: string[]; limits?: string }
    ops?: { project: string; per_action: number; actions: string[]; services: string[] }
  }
  const listings = new Map<string, Listing>()
  const announced = new Map<string, string>()
  for (const entry of snapshot.topic) {
    if (entry.kind === 'announce' && !announced.has(entry.body.provider)) {
      announced.set(entry.body.provider, entry.body.announced_at || entry.consensusAt)
    }
  }
  const fromManifest = (
    m: ServiceManifest | NonNullable<ProviderEntry['manifest']>,
    connected: boolean,
    via: Listing['registeredVia'],
  ): Listing => ({
    provider: m.provider,
    model: m.model,
    category: (m.category || 'inference').toLowerCase(),
    description: m.description || '',
    base_url: m.base_url,
    network: m.network,
    asset: m.asset,
    pricing: m.pricing,
    pay_to: m.pay_to,
    facilitator: m.facilitator,
    connected,
    registeredVia: announced.has(m.provider) ? 'hcs' : via,
    announcedAt: announced.get(m.provider),
    compute: m.compute,
    ops: m.ops,
  })
  if (manifest) listings.set(manifest.provider, fromManifest(manifest, !snapshot.errors.gateway, 'gateway'))
  for (const entry of snapshot.providers ?? []) {
    if (entry.manifest && !listings.has(entry.manifest.provider)) {
      listings.set(entry.manifest.provider, fromManifest(entry.manifest, true, entry.source ?? 'configured'))
    }
  }
  const claimed = new Set([...listings.values()].map((l) => l.base_url.replace(/\/$/, '')))
  for (const entry of snapshot.topic) {
    if (entry.kind !== 'announce') continue
    const url = entry.body.base_url.replace(/\/$/, '')
    if (claimed.has(url)) continue
    claimed.add(url)
    if (listings.has(entry.body.provider)) continue
    const a = entry.body
    const decimals = a.asset === 'HBAR' ? HBAR_DECIMALS : TREE_ASSET.decimals
    listings.set(a.provider, {
      provider: a.provider,
      model: a.model,
      category: a.category.toLowerCase(),
      description: '',
      base_url: a.base_url,
      network: a.network,
      asset: { symbol: a.asset, decimals },
      pricing: a.pricing,
      connected: false,
      registeredVia: 'hcs',
      announcedAt: a.announced_at || entry.consensusAt,
      compute: a.per_minute != null ? { per_minute: a.per_minute } : undefined,
    })
  }

  const permits = (name: string, category: string): boolean => {
    for (let node: EnsNode | undefined = nodeByName[name]; node; node = node.parent ? nodeByName[node.parent] : undefined) {
      if (node.status !== 'active' || !(node.records?.allowedServices ?? []).includes(category)) return false
    }
    return true
  }

  const services: Service[] = [...listings.values()]
    .sort((x, y) => x.category.localeCompare(y.category) || x.provider.localeCompare(y.provider))
    .map((l) => {
      const price = (atomic: number) => `${units(atomic, l.asset.decimals)} ${l.asset.symbol}`
      const perJob = l.pricing.per_1k_input === 0 && l.pricing.per_1k_output === 0
      return {
        id: `svc_${l.provider}`,
        name: l.provider,
        category: l.category.charAt(0).toUpperCase() + l.category.slice(1),
        connected: l.connected,
        resource: (RESOURCES.includes(l.category as ResourceKind) ? l.category : 'inference') as Service['resource'],
        endpoint: l.base_url,
        listing: {
          description: l.description,
          model: l.model,
          kind: l.category,
          pricing: l.ops
            ? [
                `${price(l.ops.per_action)} per repair`,
                `Repairs: ${l.ops.actions.join(', ')}`,
                `Stack: ${l.ops.project} (${l.ops.services.join(', ')})`,
              ]
            : l.compute
            ? [
                `${price(l.compute.per_minute)} per minute, prepaid`,
                ...(l.compute.max_minutes ? [`Up to ${l.compute.max_minutes} min per purchase`] : []),
                ...(l.compute.images?.length ? [`Images: ${l.compute.images.join(', ')}`] : []),
                ...(l.compute.limits ? [`Each container: ${l.compute.limits}`] : []),
              ]
            : perJob
            ? [`${price(l.pricing.minimum)} per call`]
            : [
                `${price(l.pricing.per_1k_input)} / 1K input tokens`,
                `${price(l.pricing.per_1k_output)} / 1K output tokens`,
                `${price(l.pricing.minimum)} minimum`,
              ],
          asset: l.asset.symbol,
          network: NETWORK_LABEL[hederaNetwork(l.network)],
          registeredVia: l.registeredVia,
          announcedAt: l.announcedAt,
          authorizedAgents: nodes.filter((n) => n.parent && permits(n.name, l.category)).map((n) => n.name),
        },
        details: [
          { label: 'Endpoint', value: l.base_url.replace(/^https?:\/\//, '') },
          ...(l.pay_to ? [{ label: 'Pays to', value: l.pay_to, href: hashscanUrl('account', l.pay_to) }] : []),
          ...(l.facilitator ? [{ label: 'Facilitator', value: l.facilitator.replace(/^https?:\/\//, '') }] : []),
        ],
      }
    })

  return { agents, events, policies, services, nodes: nodeByName, warnings }
}

export function toAtomic(amount: number): bigint {
  return BigInt(Math.round(amount * 10 ** TREE_ASSET.decimals))
}

export const treeAsset = TREE_ASSET
