import {
  bytesToHex,
  createPublicClient,
  decodeEventLog,
  encodeFunctionData,
  getAddress,
  http,
  keccak256,
  namehash,
  parseAbi,
  parseAbiItem,
  toBytes,
  toEventSelector,
  type Address,
  type Hash,
  type Log,
} from 'viem'
import { config } from '../config'
import { ensChain } from './chain'

export const client = createPublicClient({
  chain: ensChain,
  transport: http(config.sepoliaRpcUrl, { batch: true }),
})

export const registryAbi = parseAbi([
  'function getSubregistry(string label) view returns (address)',
  'function getResolver(string label) view returns (address)',
  'function getExpiry(uint256 anyId) view returns (uint64)',
  'function roles(uint256 resource, address account) view returns (uint256)',
  'function unregister(uint256 anyId)',
  'function renew(uint256 anyId, uint64 newExpiry)',
])

export const resolverAbi = parseAbi([
  'function text(bytes32 node, string key) view returns (string)',
  'function setText(bytes32 node, string key, string value)',
  'function getAlias(bytes name) view returns (bytes)',
  'function multicall(bytes[] data) returns (bytes[])',
])

const TRANSFER_BITS = (1n << 28n) | ((1n << 28n) << 128n)

export const registrarAbi = parseAbi([
  'function parentNodeFor(address parentRegistry, uint256 parentLabelhash) view returns (bytes32)',
  'function registerChild(address targetRegistry, address parentRegistry, string parentLabel, string label, address nameOwner, address resolver, uint64 budget, uint64 expiry) returns (uint256)',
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

export const RECORD_KEYS = ['budget', 'allowedServices', 'ratePerMinute', 'maxPerCall'] as const

export interface MandateRecords {
  budget: bigint
  maxPerCall: bigint
  ratePerMinute: bigint
  allowedServices: string[]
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
  aliasTo?: string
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
}

const lc = (a: string) => a.toLowerCase()
const addr = (a: string) => getAddress(lc(a))

export function labelhashOf(label: string): bigint {
  return BigInt(keccak256(toBytes(label)))
}

function dnsEncode(name: string): Hash {
  const parts = name.split('.').map((l) => toBytes(l))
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

function dnsDecode(data: string): string {
  if (!data || data === '0x') return ''
  const bytes = toBytes(data as Hash)
  const labels: string[] = []
  let i = 0
  while (i < bytes.length && bytes[i] !== 0) {
    const len = bytes[i++]
    labels.push(new TextDecoder().decode(bytes.slice(i, i + len)))
    i += len
  }
  return labels.join('.')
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

const LOG_RPCS = [...new Set([config.sepoliaRpcUrl, ...config.rpcFallbacks])]
const logClients = LOG_RPCS.map((url) => createPublicClient({ chain: ensChain, transport: http(url, { batch: true }) }))
let logClient = 0

async function logsFor(addresses: Address[], toBlock: bigint): Promise<Log[]> {
  const WINDOW = config.ensLogWindow
  const out: Log[] = []
  for (let from = config.fromBlock; from <= toBlock; from += WINDOW + 1n) {
    const to = from + WINDOW > toBlock ? toBlock : from + WINDOW
    out.push(...(await logClients[logClient].getLogs({ address: addresses, fromBlock: from, toBlock: to })))
  }
  return out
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

export async function loadTree(): Promise<EnsSnapshot> {
  const latestBlock = (await client.getBlockNumber()) - 3n
  const top = addr(config.topRegistry)
  const registrar = addr(config.registrar)

  const entries = new Map<string, LabelEntry>()
  const byRegistry = new Map<string, LabelEntry[]>()
  const parentOfRegistry = new Map<string, { registry: Address; tokenKey: string }>()
  const treeEvents: TreeEvent[] = []
  const pendingEvents: Array<{ kind: TreeEvent['kind']; registry: Address; key: string; log: Log; extra?: Partial<TreeEvent> }> = []

  const seen = new Set<string>()
  let frontier: Address[] = [top]
  for (let depth = 0; frontier.length > 0 && depth < 8; depth++) {
    frontier.forEach((r) => seen.add(lc(r)))
    let logs = await logsFor(frontier, latestBlock).catch(() => [] as Log[])
    for (let tried = 1; depth === 0 && logs.length === 0 && tried < logClients.length; tried++) {
      logClient = (logClient + 1) % logClients.length
      logs = await logsFor(frontier, latestBlock).catch(() => [] as Log[])
    }
    if (depth === 0 && logs.length === 0) {
      throw new Error(
        `No ${config.ensChainName} RPC returned events for the top registry ${config.topRegistry} (tried ${LOG_RPCS.map((u) => new URL(u).host).join(', ')}). The next refresh retries.`,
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
        if (!existing) {
          entries.set(key, entry)
          byRegistry.set(regKey, [...(byRegistry.get(regKey) ?? []), entry])
        }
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
        if (entry && a.resolver !== '0x0000000000000000000000000000000000000000') entry.resolver = a.resolver
      } else if (topic === TOPIC.subregistryUpdated) {
        const a = decode<{ tokenId: bigint; subregistry: Address }>(log, EV.subregistryUpdated)
        if (!a || /^0x0+$/.test(a.subregistry)) continue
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
  for (const log of await logsFor([registrar], latestBlock)) {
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

  const stateCalls = reachable.flatMap((e) => [
    { address: e.registry, abi: registryAbi, functionName: 'getExpiry', args: [e.labelhash] } as const,
    { address: e.registry, abi: registryAbi, functionName: 'getResolver', args: [e.label] } as const,
    { address: e.registry, abi: registryAbi, functionName: 'getSubregistry', args: [e.label] } as const,
    { address: registrar, abi: registrarAbi, functionName: 'parentNodeFor', args: [e.registry, e.labelhash] } as const,
  ])
  const state = await client.multicall({ contracts: stateCalls, allowFailure: true })

  const now = Date.now()
  const nodes: EnsNode[] = reachable.map((entry, i) => {
    const [expiryR, resolverR, subR, boundR] = state.slice(i * 4, i * 4 + 4)
    const name = fullName(entry)
    const expiry = expiryR.status === 'success' ? Number(expiryR.result as bigint) * 1000 : undefined
    const liveResolver = resolverR.status === 'success' ? (resolverR.result as Address) : undefined
    const liveSub = subR.status === 'success' ? (subR.result as Address) : undefined
    const mint = minted.get(`${lc(entry.registry)}:${entry.label}`)
    const isZero = (a?: string) => !a || /^0x0+$/.test(a)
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
      bound: boundR.status === 'success' && !/^0x0+$/.test(boundR.result as string),
      createdTx: mint?.tx ?? entry.createdTx,
      createdAt: undefined,
      revokedAt: undefined,
    }
  })

  const aliased = nodes.filter((n) => n.resolver)
  const aliasResults = await client.multicall({
    contracts: aliased.map(
      (n) =>
        ({
          address: n.resolver!,
          abi: resolverAbi,
          functionName: 'getAlias',
          args: [dnsEncode(n.name)],
        }) as const,
    ),
    allowFailure: true,
  })
  aliased.forEach((node, i) => {
    const r = aliasResults[i]
    if (r.status !== 'success') return
    const target = dnsDecode(r.result as string)
    if (target) node.aliasTo = target
  })

  const recordCalls = nodes.flatMap((n) =>
    RECORD_KEYS.map(
      (key) =>
        ({
          address: n.resolver ?? '0x0000000000000000000000000000000000000000',
          abi: resolverAbi,
          functionName: 'text',
          args: [namehash(n.name), key],
        }) as const,
    ),
  )
  const records = await client.multicall({ contracts: recordCalls, allowFailure: true })
  nodes.forEach((node, i) => {
    if (!node.resolver) {
      node.recordsError = 'No resolver recorded for this name'
      return
    }
    const [budget, services, rate, perCall] = records.slice(i * 4, i * 4 + 4).map((r) =>
      r.status === 'success' ? (r.result as string) : '',
    )
    const int = (v: string) => (/^\d+$/.test(v) ? BigInt(v) : undefined)
    const b = int(budget)
    if (b === undefined) {
      node.recordsError = 'Budget record missing or malformed'
      return
    }
    node.records = {
      budget: b,
      maxPerCall: int(perCall) ?? b,
      ratePerMinute: int(rate) ?? 0n,
      allowedServices: services.split(',').map((s) => s.trim()).filter(Boolean),
    }
  })

  const byName = new Map(nodes.map((n) => [n.name, n]))
  for (const node of nodes) {
    if (node.records || !node.aliasTo) continue
    const target = byName.get(node.aliasTo)
    if (target?.records) {
      node.records = target.records
      node.recordsError = undefined
    }
  }

  const lockProbes = nodes.map(async (node) => {
    if (!node.resolver || !node.owner || !node.records) return
    try {
      await client.call({
        account: node.owner!,
        to: node.resolver!,
        data: encodeFunctionData({
          abi: resolverAbi,
          functionName: 'setText',
          args: [namehash(node.name), 'budget', node.records.budget.toString()],
        }),
      })
      node.locked = false
    } catch {
      node.locked = true
    }
  })
  const roleCalls = nodes.flatMap((n, i) => {
    const entry = reachable[i]
    return n.owner && entry
      ? [
          {
            address: n.registry,
            abi: registryAbi,
            functionName: 'roles',
            args: [entry.tokenId, n.owner],
          } as const,
        ]
      : []
  })
  const [roleResults] = await Promise.all([
    client.multicall({ contracts: roleCalls, allowFailure: true }),
    Promise.all(lockProbes),
  ])
  let roleCursor = 0
  nodes.forEach((node, i) => {
    if (!node.owner || !reachable[i]) return
    const r = roleResults[roleCursor++]
    if (r.status === 'success') node.transferable = ((r.result as bigint) & TRANSFER_BITS) !== 0n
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

  await timestampsFor(treeEvents.map((e) => e.block))
  for (const e of treeEvents) e.timestamp = blockTimes.get(e.block)
  for (const node of nodes) {
    const created = treeEvents.find((e) => e.name === node.name && (e.kind === 'minted' || e.kind === 'registered'))
    node.createdAt = created?.timestamp
    if (node.status === 'revoked') {
      node.revokedAt = [...treeEvents].reverse().find((e) => e.name === node.name && e.kind === 'unregistered')?.timestamp
    }
  }

  treeEvents.sort((a, b) => (a.block === b.block ? a.logIndex - b.logIndex : Number(a.block - b.block)))
  return { nodes, events: treeEvents, latestBlock }
}
