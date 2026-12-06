import { encodeFunctionData, getAddress, parseAbi, type Address, type Hex } from 'viem'
import { withToken } from '../auth/adminToken'
import { config } from '../config'
import { client, dnsEncode, resolverAbi, type EnsNode } from './ens'
import { failure, runnerUrl } from './runner'
import { send, sendValue, setRecords, type Sent } from './wallet'

export interface HederaWallet {
  evm_address: string
  public_key: string
  account_id: string | null
  status: 'unfunded' | 'activating' | 'ready'
  error?: string | null
  network: string
  usdc: string
}

export interface RunnerWallets {
  key_file: string
  watcher: Address
  trader: Address
  trader_account?: Address | null
  signers: Record<string, Address>
  hedera: HederaWallet
  quarantine: string
  trading: boolean
  agent_accounts?: unknown
  agentAccounts?: unknown
  treasury?: unknown
}

export interface GatewayWallet {
  hedera: HederaWallet
  topic: string | null
}

export const ROLES_CHANGED: Hex = '0x0d35bf721a39b614de00ca5038e1deb0cb0c69a278645e83405a7226cf80ba3c'

const rolesAbi = parseAbi([
  'function grantSetterRoles(bytes setterCall, address account) returns (bool)',
  'function revokeRoles(uint256 resource, uint256 roleBitmap, address account) returns (bool)',
])

const accountAbi = parseAbi(['function agent() view returns (address)', 'function setAgent(address next)'])

const quarantineSetter = encodeFunctionData({ abi: resolverAbi, functionName: 'setText', args: ['0x', 'quarantined', ''] })

export async function getRunnerWallets(signal?: AbortSignal): Promise<RunnerWallets> {
  const response = await fetch(runnerUrl('/v1/wallets'), { signal })
  if (!response.ok) throw await failure(response)
  return (await response.json()) as RunnerWallets
}

export async function getGatewayWallet(signal?: AbortSignal): Promise<GatewayWallet> {
  const response = await fetch(`${config.gatewayUrl}/v1/wallet`, { signal })
  if (!response.ok) throw new Error(`The gateway answered ${response.status}`)
  return (await response.json()) as GatewayWallet
}

export async function createTopic(alsoKeys: string[]): Promise<string> {
  const response = await withToken('gateway', (auth) =>
    fetch(`${config.gatewayUrl}/v1/admin/topic`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', ...auth },
      body: JSON.stringify({ also: alsoKeys }),
    }),
  )
  const body = (await response.json().catch(() => ({}))) as { topic?: string; error?: string }
  if (!response.ok || !body.topic) throw new Error(body.error ?? `The gateway answered ${response.status}`)
  return body.topic
}

export function same(a?: string | null, b?: string | null): boolean {
  return Boolean(a && b && a.toLowerCase() === b.toLowerCase())
}

export async function watcherCanWrite(node: EnsNode, watcher: Address): Promise<boolean> {
  if (!node.resolver) return false
  const current = node.records?.raw.quarantined?.trim() || '0'
  try {
    await client.call({
      account: watcher,
      to: getAddress(node.resolver.toLowerCase()),
      data: encodeFunctionData({
        abi: resolverAbi,
        functionName: 'setText',
        args: [dnsEncode(node.name), 'quarantined', current],
      }),
    })
    return true
  } catch {
    return false
  }
}

export async function traderOf(account: Address): Promise<Address | undefined> {
  try {
    return await client.readContract({ address: account, abi: accountAbi, functionName: 'agent' })
  } catch {
    return undefined
  }
}

export function balanceOf(address: Address): Promise<bigint> {
  return client.getBalance({ address })
}

export function setSigner(node: EnsNode, signer: Address): Promise<Sent> {
  return setRecords({ name: node.name, resolver: node.resolver }, [['signer', signer]])
}

export function setTrader(account: Address, trader: Address): Promise<Sent> {
  return send({ address: account, abi: accountAbi, functionName: 'setAgent', args: [trader] })
}

export function fund(address: Address, wei: bigint): Promise<Sent> {
  return sendValue(address, wei)
}

interface RolesLog {
  topics: Hex[]
  data: Hex
  blockNumber: Hex
  logIndex: Hex
}

function wordAt(data: Hex, index: number): bigint {
  const word = data.slice(2 + index * 64, 2 + (index + 1) * 64)
  return word ? BigInt(`0x${word}`) : 0n
}

function topicAddress(topic: Hex): Address {
  return getAddress(`0x${topic.slice(26)}`)
}

export async function authorizeWatcher(resolver: Address, watcher: Address): Promise<{ sent: Sent[]; revoked: Address[]; note?: string }> {
  const sent: Sent[] = []
  const granted = await send({ address: resolver, abi: rolesAbi, functionName: 'grantSetterRoles', args: [quarantineSetter, watcher] })
  sent.push(granted)
  const receipt = await client.getTransactionReceipt({ hash: granted.hash })
  const grant = receipt.logs.find((l) => l.topics[0] === ROLES_CHANGED && same(l.address, resolver))
  if (!grant?.topics[1]) return { sent, revoked: [], note: 'The watcher already had the role.' }
  const resource = grant.topics[1]
  let logs: RolesLog[]
  try {
    logs = (await client.request({
      method: 'eth_getLogs',
      params: [{ address: resolver, topics: [ROLES_CHANGED, resource], fromBlock: `0x${config.fromBlock.toString(16)}`, toBlock: 'latest' }],
    } as never)) as RolesLog[]
  } catch (e) {
    return { sent, revoked: [], note: `Couldn't scan for older watchers (${e instanceof Error ? e.message : String(e)}). Set VITE_ENS_FROM_BLOCK to the deploy block.` }
  }
  const latest = new Map<Address, bigint>()
  for (const log of logs) {
    if (!log.topics[2]) continue
    latest.set(topicAddress(log.topics[2]), wordAt(log.data, 1))
  }
  const revoked: Address[] = []
  for (const [account, roles] of latest) {
    if (roles === 0n || same(account, watcher)) continue
    sent.push(await send({ address: resolver, abi: rolesAbi, functionName: 'revokeRoles', args: [BigInt(resource), roles, account] }))
    revoked.push(account)
  }
  return { sent, revoked }
}
