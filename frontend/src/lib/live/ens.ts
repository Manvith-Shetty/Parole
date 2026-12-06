import {
  bytesToHex,
  createPublicClient,
  decodeAbiParameters,
  decodeEventLog,
  encodeFunctionData,
  getAddress,
  http,
  keccak256,
  parseAbi,
  parseAbiItem,
  toBytes,
  toEventSelector,
  zeroHash,
  type Address,
  type Hash,
  type Hex,
  type Log,
} from 'viem'
import { config } from '../config'
import { ensChain } from './chain'

export const client = createPublicClient({
  chain: ensChain,
  transport: http(config.ensRpcUrl, { batch: true }),
})

export const registryAbi = parseAbi([
  'function getSubregistry(string label) view returns (address)',
  'function getResolver(string label) view returns (address)',
  'function getExpiry(uint256 anyId) view returns (uint64)',
  'function roles(uint256 anyId, address account) view returns (uint256)',
  'function unregister(uint256 anyId)',
  'function renew(uint256 anyId, uint64 newExpiry)',
])

export const resolverAbi = parseAbi([
  'function resolve(bytes name, bytes data) view returns (bytes)',
  'function setText(bytes name, string key, string value)',
  'function multicall(bytes[] calls) returns (bytes[])',
])

const textAbi = parseAbi(['function text(bytes32 node, string key) view returns (string)'])

const TRANSFER_BITS = (1n << 28n) | ((1n << 28n) << 128n)

export const registrarAbi = parseAbi([
  'function parentNameFor(address parentRegistry, uint256 parentLabelhash) view returns (bytes)',
  'function registerChild(address targetRegistry, address parentRegistry, string parentLabel, string label, address nameOwner, address resolver, uint64 budget, uint64 expiry) returns (uint256)',
  'error NotOwner()',
  'error NotMinter()',
  'error WrongRegistry(address expected, address given)',
  'error ParentNotBound()',
  'error ParentExpired()',
  'error ParentResolverUnset()',
  'error BadBudgetRecord()',
  'error BudgetExceedsParent(uint64 budget, uint64 parentBudget)',
  'error ExpiryExceedsParent(uint64 expiry, uint64 parentExpiry)',
  'error ExpiryNotFuture()',
  'error NameNotAvailable()',
  'error InvalidOwner()',
])

const EV = {
  labelRegistered: parseAbiItem(
    'event LabelRegistered(uint256 indexed tokenId, bytes32 indexed labelHash, string label, address owner, uint64 expiry, address indexed sender)',
  ),
  labelUnregistered: parseAbiItem('event LabelUnregistered(uint256 indexed tokenId, address indexed sender)'),
  expiryUpdated: parseAbiItem(
    'event ExpiryUpdated(uint256 indexed tokenId, uint64 indexed newExpiry, address indexed sender)',
  ),
  resolverUpdated: parseAbiItem(
    'event ResolverUpdated(uint256 indexed tokenId, address indexed resolver, address indexed sender)',
  ),
  subregistryUpdated: parseAbiItem(
    'event SubregistryUpdated(uint256 indexed tokenId, address indexed subregistry, address indexed sender)',
  ),
  mandateRegistered: parseAbiItem(
    'event MandateRegistered(address indexed targetRegistry, string label, address owner, address resolver, uint64 expiry, uint64 budget, uint256 tokenId)',
  ),
}

export const RECORD_KEYS = [
  'budget',
  'maxPerCall',
  'ratePerMinute',
  'allowedServices',
  'allowedAssets',
  'swapBudget',
  'swapMaxPerCall',
  'quarantined',
  'quarantineAllows',
  'quarantineMaxPerCall',
  'quarantineSwapMaxPerCall',
  'signer',
  'agent-context',
] as const

export type RecordKey = (typeof RECORD_KEYS)[number]

export interface MandateRecords {
  budget: bigint
  maxPerCall: bigint
  ratePerMinute: bigint
  allowedServices: string[]
  allowedAssets: string[]
  swapBudget?: bigint
  swapMaxPerCall?: bigint
  quarantined?: string
  quarantineAllows: string[]
  quarantineMaxPerCall: bigint
  quarantineSwapMaxPerCall?: bigint
  signer?: string
  agentContext?: string
  raw: Partial<Record<RecordKey, string>>
}

export type NodeStatus = 'active' | 'expired' | 'revoked'

export interface TreeEvent {
  kind: 'registered' | 'minted' | 'unregistered' | 'renewed'
  name: string
  parent?: string
  budget?: bigint
  expiry?: bigint
  sender?: Address
  block: bigint
  logIndex: number
  txHash: Hash
  timestamp?: number
}

export interface EnsNode {
  name: string
  label: string
  parent?: string
  registry: Address
  labelhash: bigint
  subregistry?: Address
  resolver?: Address
  owner?: Address
  expiresAt?: number
  status: NodeStatus
  records?: MandateRecords
  recordsError?: string
  mintBudget?: bigint
  mintSource: 'registrar' | 'direct'
  locked?: boolean
  transferable?: boolean
  bound: boolean
  createdAt?: number
  createdTx?: Hash
  revokedAt?: number
}

export interface EnsSnapshot {
  nodes: EnsNode[]
  events: TreeEvent[]
  latestBlock: bigint
  scanErrors: string[]
}

export interface LoadOptions {
  fresh?: boolean
  throughBlock?: bigint
}

const lc = (a: string) => a.toLowerCase()
const addr = (a: string) => getAddress(lc(a))
const isZero = (a?: string) => !a || /^0x0*$/.test(a)

export function labelhashOf(label: string): bigint {
  return BigInt(keccak256(toBytes(label)))
}

export function dnsEncode(name: string): Hex {
  const parts = name
    .split('.')
    .filter(Boolean)
    .map((l) => toBytes(l))
  const out = new Uint8Array(parts.reduce((n, p) => n + 1 + p.length, 0) + 1)
  let o = 0
  for (const p of parts) {
    out[o++] = p.length
    out.set(p, o)
    o += p.length
  }
  out[o] = 0
  return bytesToHex(out)
}

export function textCall(key: string): Hex {
  return encodeFunctionData({ abi: textAbi, functionName: 'text', args: [zeroHash, key] })
}

export function decodeText(ret: Hex | undefined): string {
  if (!ret || ret.length < 2 + 128) return ''
  try {
    const [value] = decodeAbiParameters([{ type: 'string' }], ret)
    return value
  } catch {
    return ''
  }
}

export function quarantineReason(raw: string | undefined): string | undefined {
  const value = (raw ?? '').trim()
  return value === '' || value === '0' ? undefined : value
}

const tokenKey = (id: bigint) => (id >> 32n).toString(16)

const blockTimes = new Map<bigint, number>()

async function timestampsFor(blocks: bigint[]): Promise<void> {
  const missing = [...new Set(blocks)].filter((b) => !blockTimes.has(b))
  await Promise.all(
    missing.map(async (blockNumber) => {
      const block = await client.getBlock({ blockNumber })
      blockTimes.set(blockNumber, Number(block.timestamp) * 1000)
    }),
  )
}

const LOG_RPCS = [...new Set([config.ensRpcUrl, ...config.rpcFallbacks].filter(Boolean))]
const logClients = LOG_RPCS.map((url) => createPublicClient({ chain: ensChain, transport: http(url, { batch: true }) }))
let logClient = 0

async function logsFrom(index: number, addresses: Address[], toBlock: bigint): Promise<Log[]> {
  const WINDOW = config.ensLogWindow
  const out: Log[] = []
  for (let from = config.fromBlock; from <= toBlock; from += WINDOW + 1n) {
    const to = from + WINDOW > toBlock ? toBlock : from + WINDOW
    out.push(...(await logClients[index].getLogs({ address: addresses, fromBlock: from, toBlock: to })))
  }
  return out
}

async function logsFor(addresses: Address[], toBlock: bigint, requireSome: boolean): Promise<Log[]> {
  let lastError: unknown
  for (let tried = 0; tried < logClients.length; tried++) {
    const index = (logClient + tried) % logClients.length
    try {
      const logs = await logsFrom(index, addresses, toBlock)
      if (requireSome && logs.length === 0 && tried < logClients.length - 1) continue
      logClient = index
      return logs
    } catch (error) {
      lastError = error
    }
  }
  if (lastError) throw lastError
  return []
}

function describeError(error: unknown): string {
  if (error instanceof Error) return (error as Error & { shortMessage?: string }).shortMessage ?? error.message
  return String(error)
}

type TreeEventAbi = (typeof EV)[keyof typeof EV]

function decode<T>(log: Log, event: TreeEventAbi): T | null {
  try {
    return decodeEventLog({ abi: [event], data: log.data, topics: log.topics }).args as T
  } catch {
    return null
  }
}

const TOPIC = Object.fromEntries(
  Object.entries(EV).map(([key, event]) => [key, toEventSelector(event)]),
) as Record<keyof typeof EV, Hash>

interface LabelEntry {
  registry: Address
  label: string
  labelhash: bigint
  tokenId: bigint
  createdBlock: bigint
  createdLogIndex: number
  createdTx: Hash
  owner: Address
  lastActivation: bigint
  lastUnregister?: bigint
  unregisterTx?: Hash
  resolver?: Address
  subregistry?: Address
}

const int = (v: string | undefined) => {
  const t = (v ?? '').trim()
  return /^\d+$/.test(t) ? BigInt(t) : undefined
}

const csv = (v: string | undefined) =>
  (v ?? '')
    .split(',')
    .map((s) => s.trim())
    .filter(Boolean)

function parseRecords(raw: Partial<Record<RecordKey, string>>, failed: Set<RecordKey>): MandateRecords | string {
  const budget = int(raw.budget)
  if (budget === undefined) return failed.has('budget') ? 'Budget record unreadable' : 'Budget record missing or malformed'
  const signer = (raw.signer ?? '').trim()
  const agentContext = (raw['agent-context'] ?? '').trim()
  return {
    budget,
    maxPerCall: int(raw.maxPerCall) ?? budget,
    ratePerMinute: int(raw.ratePerMinute) ?? 0n,
    allowedServices: csv(raw.allowedServices),
    allowedAssets: csv(raw.allowedAssets),
    swapBudget: int(raw.swapBudget),
    swapMaxPerCall: int(raw.swapMaxPerCall),
    quarantined: failed.has('quarantined') ? 'quarantine record unreadable' : quarantineReason(raw.quarantined),
    quarantineAllows: csv(raw.quarantineAllows),
    quarantineMaxPerCall: int(raw.quarantineMaxPerCall) ?? 0n,
    quarantineSwapMaxPerCall: int(raw.quarantineSwapMaxPerCall),
    signer: signer || undefined,
    agentContext: agentContext || undefined,
    raw,
  }
}

export async function loadTree(options: LoadOptions = {}): Promise<EnsSnapshot> {
  if (!config.treeConfigured) {
    throw new Error(
      `No mandate tree is configured. Set VITE_ENS_TOP_REGISTRY (and VITE_ENS_REGISTRAR, VITE_ENS_FROM_BLOCK) to the addresses DeployQuarantine printed on ${config.ensNetworkLabel}.`,
    )
  }
  const head = await client.getBlockNumber({ cacheTime: options.fresh ? 0 : undefined })
  let latestBlock = options.fresh ? head : head - 3n
  if (options.throughBlock !== undefined && options.throughBlock > latestBlock) latestBlock = options.throughBlock
  const top = addr(config.topRegistry)
  const registrar = config.registrar ? addr(config.registrar) : undefined
  const scanErrors: string[] = []

  const entries = new Map<string, LabelEntry>()
  const parentOfRegistry = new Map<string, { registry: Address; tokenKey: string }>()
  const treeEvents: TreeEvent[] = []
  const pendingEvents: Array<{ kind: TreeEvent['kind']; registry: Address; key: string; log: Log; extra?: Partial<TreeEvent> }> = []

  const seen = new Set<string>()
  let frontier: Address[] = [top]
  for (let depth = 0; frontier.length > 0 && depth < 8; depth++) {
    frontier.forEach((r) => seen.add(lc(r)))
    let logs: Log[]
    try {
      logs = await logsFor(frontier, latestBlock, depth === 0)
    } catch (error) {
      if (depth === 0) {
        throw new Error(
          `No ${config.ensNetworkLabel} RPC returned events for the top registry ${config.topRegistry} (tried ${LOG_RPCS.map((u) => new URL(u).host).join(', ')}): ${describeError(error)}`,
        )
      }
      scanErrors.push(
        `Couldn't read events for ${frontier.length} registr${frontier.length === 1 ? 'y' : 'ies'} at depth ${depth}, so agents under them are missing: ${describeError(error)}`,
      )
      break
    }
    if (depth === 0 && logs.length === 0) {
      throw new Error(
        `No ${config.ensNetworkLabel} RPC returned events for the top registry ${config.topRegistry} since block ${config.fromBlock} (tried ${LOG_RPCS.map((u) => new URL(u).host).join(', ')}).`,
      )
    }
    const next: Address[] = []

    for (const log of logs) {
      const registry = addr(log.address)
      const topic = log.topics[0]
      const regKey = lc(registry)

      if (topic === TOPIC.labelRegistered) {
        const a = decode<{ tokenId: bigint; labelHash: Hash; label: string; owner: Address }>(log, EV.labelRegistered)
        if (!a) continue
        const key = `${regKey}:${tokenKey(a.tokenId)}`
        const existing = entries.get(key)
        const entry: LabelEntry = existing ?? {
          registry,
          label: a.label,
          labelhash: BigInt(a.labelHash),
          tokenId: a.tokenId,
          createdBlock: log.blockNumber!,
          createdLogIndex: log.logIndex!,
          createdTx: log.transactionHash!,
          owner: a.owner,
          lastActivation: log.blockNumber!,
        }
        entry.lastActivation = log.blockNumber!
        entry.owner = a.owner
        entry.tokenId = a.tokenId
        if (!existing) entries.set(key, entry)
        pendingEvents.push({ kind: 'registered', registry, key, log })
      } else if (topic === TOPIC.labelUnregistered) {
        const a = decode<{ tokenId: bigint; sender: Address }>(log, EV.labelUnregistered)
        if (!a) continue
        pendingEvents.push({ kind: 'unregistered', registry, key: `${regKey}:${tokenKey(a.tokenId)}`, log, extra: { sender: a.sender } })
      } else if (topic === TOPIC.expiryUpdated) {
        const a = decode<{ tokenId: bigint; newExpiry: bigint; sender: Address }>(log, EV.expiryUpdated)
        if (!a) continue
        pendingEvents.push({ kind: 'renewed', registry, key: `${regKey}:${tokenKey(a.tokenId)}`, log, extra: { expiry: a.newExpiry, sender: a.sender } })
      } else if (topic === TOPIC.resolverUpdated) {
        const a = decode<{ tokenId: bigint; resolver: Address }>(log, EV.resolverUpdated)
        const entry = a && entries.get(`${regKey}:${tokenKey(a.tokenId)}`)
        if (entry && !isZero(a.resolver)) entry.resolver = a.resolver
      } else if (topic === TOPIC.subregistryUpdated) {
        const a = decode<{ tokenId: bigint; subregistry: Address }>(log, EV.subregistryUpdated)
        if (!a || isZero(a.subregistry)) continue
        const sub = addr(a.subregistry)
        const entry = entries.get(`${regKey}:${tokenKey(a.tokenId)}`)
        if (entry) entry.subregistry = sub
        parentOfRegistry.set(lc(sub), { registry, tokenKey: tokenKey(a.tokenId) })
        if (!seen.has(lc(sub))) next.push(sub)
      }
    }
    frontier = [...new Set(next.map(lc))].map(addr)
  }

  const minted = new Map<string, { budget: bigint; resolver: Address; tx: Hash; block: bigint; logIndex: number }>()
  if (registrar) {
    try {
      for (const log of await logsFor([registrar], latestBlock, false)) {
        if (log.topics[0] !== TOPIC.mandateRegistered) continue
        const a = decode<{ targetRegistry: Address; label: string; resolver: Address; budget: bigint }>(log, EV.mandateRegistered)
        if (!a) continue
        minted.set(`${lc(a.targetRegistry)}:${a.label}`, {
          budget: a.budget,
          resolver: a.resolver,
          tx: log.transactionHash!,
          block: log.blockNumber!,
          logIndex: log.logIndex!,
        })
      }
    } catch (error) {
      scanErrors.push(`Couldn't read the MandateRegistrar's events, so mint budgets and links are missing: ${describeError(error)}`)
    }
  }

  const nameOf = new Map<LabelEntry, string>()
  const fullName = (entry: LabelEntry, guard = 0): string => {
    const cached = nameOf.get(entry)
    if (cached) return cached
    const parentLink = parentOfRegistry.get(lc(entry.registry))
    const parentEntry = parentLink && entries.get(`${lc(parentLink.registry)}:${parentLink.tokenKey}`)
    const name = parentEntry && guard < 8 ? `${entry.label}.${fullName(parentEntry, guard + 1)}` : entry.label
    nameOf.set(entry, name)
    return name
  }
  const reachable = [...entries.values()].filter(
    (e) => lc(e.registry) === lc(top) || parentOfRegistry.has(lc(e.registry)),
  )

  for (const p of pendingEvents) {
    const entry = entries.get(p.key)
    if (!entry) continue
    if (p.kind === 'unregistered') {
      entry.lastUnregister = p.log.blockNumber!
      entry.unregisterTx = p.log.transactionHash!
    }
    if (p.kind === 'renewed' && p.log.blockNumber! > entry.lastActivation) entry.lastActivation = p.log.blockNumber!
  }

  const [expiries, resolvers, subregistries, bindings] = await Promise.all([
    client.multicall({
      contracts: reachable.map((e) => ({ address: e.registry, abi: registryAbi, functionName: 'getExpiry', args: [e.labelhash] }) as const),
      allowFailure: true,
    }),
    client.multicall({
      contracts: reachable.map((e) => ({ address: e.registry, abi: registryAbi, functionName: 'getResolver', args: [e.label] }) as const),
      allowFailure: true,
    }),
    client.multicall({
      contracts: reachable.map((e) => ({ address: e.registry, abi: registryAbi, functionName: 'getSubregistry', args: [e.label] }) as const),
      allowFailure: true,
    }),
    registrar
      ? client.multicall({
          contracts: reachable.map(
            (e) => ({ address: registrar, abi: registrarAbi, functionName: 'parentNameFor', args: [e.registry, e.labelhash] }) as const,
          ),
          allowFailure: true,
        })
      : Promise.resolve(reachable.map(() => ({ status: 'failure' as const, error: new Error('no registrar') }))),
  ])

  const now = Date.now()
  const nodes: EnsNode[] = reachable.map((entry, i) => {
    const expiryR = expiries[i]
    const resolverR = resolvers[i]
    const subR = subregistries[i]
    const boundR = bindings[i]
    const name = fullName(entry)
    const expiry = expiryR.status === 'success' ? Number(expiryR.result) * 1000 : undefined
    const liveResolver = resolverR.status === 'success' ? resolverR.result : undefined
    const liveSub = subR.status === 'success' ? subR.result : undefined
    const mint = minted.get(`${lc(entry.registry)}:${entry.label}`)
    const resolver = !isZero(liveResolver) ? liveResolver : (entry.resolver ?? mint?.resolver)
    const revoked = entry.lastUnregister !== undefined && entry.lastUnregister >= entry.lastActivation
    const status: NodeStatus =
      revoked && (expiry === undefined || expiry <= now) ? 'revoked' : expiry !== undefined && expiry <= now ? 'expired' : 'active'

    return {
      name,
      label: entry.label,
      parent: name.includes('.') ? name.slice(name.indexOf('.') + 1) : undefined,
      registry: entry.registry,
      labelhash: entry.labelhash,
      subregistry: !isZero(liveSub) ? liveSub : entry.subregistry,
      resolver,
      owner: entry.owner,
      expiresAt: expiry,
      status,
      mintBudget: mint?.budget,
      mintSource: mint ? 'registrar' : 'direct',
      bound: boundR.status === 'success' && typeof boundR.result === 'string' && boundR.result !== '0x',
      createdTx: mint?.tx ?? entry.createdTx,
      createdAt: undefined,
      revokedAt: undefined,
    }
  })

  const recordCalls = nodes.flatMap((node) =>
    node.resolver
      ? RECORD_KEYS.map((key) => ({
          node,
          key,
          call: {
            address: node.resolver!,
            abi: resolverAbi,
            functionName: 'resolve',
            args: [dnsEncode(node.name), textCall(key)],
          } as const,
        }))
      : [],
  )
  const recordResults = await client.multicall({ contracts: recordCalls.map((c) => c.call), allowFailure: true })
  const rawByNode = new Map<EnsNode, { raw: Partial<Record<RecordKey, string>>; failed: Set<RecordKey> }>()
  recordCalls.forEach(({ node, key }, i) => {
    const bucket = rawByNode.get(node) ?? { raw: {}, failed: new Set<RecordKey>() }
    rawByNode.set(node, bucket)
    const result = recordResults[i]
    if (result.status === 'success') bucket.raw[key] = decodeText(result.result)
    else bucket.failed.add(key)
  })
  for (const node of nodes) {
    if (!node.resolver) {
      node.recordsError = 'No resolver recorded for this name'
      continue
    }
    const bucket = rawByNode.get(node) ?? { raw: {}, failed: new Set<RecordKey>() }
    const parsed = parseRecords(bucket.raw, bucket.failed)
    if (typeof parsed === 'string') node.recordsError = parsed
    else node.records = parsed
  }

  const lockProbes = nodes.map(async (node) => {
    if (!node.resolver || !node.owner || !node.records) return
    try {
      await client.call({
        account: node.owner,
        to: node.resolver,
        data: encodeFunctionData({
          abi: resolverAbi,
          functionName: 'setText',
          args: [dnsEncode(node.name), 'budget', node.records.budget.toString()],
        }),
      })
      node.locked = false
    } catch {
      node.locked = true
    }
  })
  const owned = nodes
    .map((node, i) => ({ node, entry: reachable[i] }))
    .filter((x): x is { node: EnsNode & { owner: Address }; entry: LabelEntry } => Boolean(x.node.owner && x.entry))
  const [roleResults] = await Promise.all([
    client.multicall({
      contracts: owned.map(
        ({ node, entry }) => ({ address: node.registry, abi: registryAbi, functionName: 'roles', args: [entry.tokenId, node.owner] }) as const,
      ),
      allowFailure: true,
    }),
    Promise.all(lockProbes),
  ])
  owned.forEach(({ node }, i) => {
    const r = roleResults[i]
    if (r.status === 'success') node.transferable = (r.result & TRANSFER_BITS) !== 0n
  })

  const nameByKey = new Map<string, string>()
  for (const [key, entry] of entries) if (reachable.includes(entry)) nameByKey.set(key, fullName(entry))

  for (const p of pendingEvents) {
    const name = nameByKey.get(p.key)
    if (!name) continue
    const entry = entries.get(p.key)!
    const mint = minted.get(`${lc(entry.registry)}:${entry.label}`)
    if (p.kind === 'registered') {
      treeEvents.push({
        kind: mint ? 'minted' : 'registered',
        name,
        parent: name.includes('.') ? name.slice(name.indexOf('.') + 1) : undefined,
        budget: mint?.budget,
        block: p.log.blockNumber!,
        logIndex: p.log.logIndex!,
        txHash: p.log.transactionHash!,
      })
    } else {
      if (p.kind === 'renewed' && p.log.blockNumber === entry.createdBlock) continue
      treeEvents.push({
        kind: p.kind,
        name,
        expiry: p.extra?.expiry,
        sender: p.extra?.sender,
        block: p.log.blockNumber!,
        logIndex: p.log.logIndex!,
        txHash: p.log.transactionHash!,
      })
    }
  }

  try {
    await timestampsFor(treeEvents.map((e) => e.block))
  } catch (error) {
    scanErrors.push(`Couldn't read block times, so some tree events show the current time: ${describeError(error)}`)
  }
  for (const e of treeEvents) e.timestamp = blockTimes.get(e.block)
  for (const node of nodes) {
    const created = treeEvents.find((e) => e.name === node.name && (e.kind === 'minted' || e.kind === 'registered'))
    node.createdAt = created?.timestamp
    if (node.status === 'revoked') {
      node.revokedAt = [...treeEvents].reverse().find((e) => e.name === node.name && e.kind === 'unregistered')?.timestamp
    }
  }

  treeEvents.sort((a, b) => (a.block === b.block ? a.logIndex - b.logIndex : Number(a.block - b.block)))
  return { nodes, events: treeEvents, latestBlock, scanErrors }
}
