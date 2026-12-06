import {
  BaseError,
  ContractFunctionRevertedError,
  createWalletClient,
  custom,
  encodeFunctionData,
  getAddress,
  UserRejectedRequestError,
  type Address,
  type EIP1193Provider,
  type Hash,
} from 'viem'
import { ensChain } from './chain'
import { config } from '../config'
import { client, dnsEncode, labelhashOf, registrarAbi, registryAbi, resolverAbi, type RecordKey } from './ens'

declare global {
  interface Window {
    ethereum?: EIP1193Provider
  }
}

export function hasInjectedWallet(): boolean {
  return typeof window !== 'undefined' && Boolean(window.ethereum)
}

function walletClient() {
  if (!window.ethereum) {
    throw new Error(
      `No browser wallet found. The agent tree lives on ${config.ensNetworkLabel}, so this needs an Ethereum wallet such as MetaMask, not a Hedera account.`,
    )
  }
  return createWalletClient({ chain: ensChain, transport: custom(window.ethereum) })
}

async function ensureChain(wallet: ReturnType<typeof walletClient>) {
  const chainId = await wallet.getChainId()
  if (chainId === ensChain.id) return
  try {
    await wallet.switchChain({ id: ensChain.id })
  } catch {
    await wallet.addChain({ chain: ensChain })
    await wallet.switchChain({ id: ensChain.id })
  }
}

export async function connect(): Promise<Address> {
  const wallet = walletClient()
  const [account] = await wallet.requestAddresses()
  await ensureChain(wallet)
  return getAddress(account)
}

export async function sendValue(to: Address, value: bigint): Promise<Sent> {
  const wallet = walletClient()
  await ensureChain(wallet)
  const [account] = await wallet.getAddresses()
  if (!account) throw new Error('Connect a wallet first.')
  const hash = await wallet.sendTransaction({ account, to, value, chain: ensChain })
  const receipt = await client.waitForTransactionReceipt({ hash })
  if (receipt.status !== 'success') throw new Error(`Transaction ${hash} reverted.`)
  return { hash, block: receipt.blockNumber }
}

export async function currentAccount(): Promise<Address | undefined> {
  if (!window.ethereum) return undefined
  const [account] = await walletClient().getAddresses()
  return account ? getAddress(account) : undefined
}

const REASONS: Record<string, (args: readonly unknown[]) => string> = {
  NotOwner: () => "Only the MandateRegistrar's owner can do this.",
  NotMinter: () => "The connected account isn't the MandateRegistrar's owner or an approved minter, so it can't register children.",
  WrongRegistry: ([expected, given]) =>
    `The parent's subregistry is ${String(expected)}, not ${String(given)}. Refresh the tree and try again.`,
  BudgetExceedsParent: ([budget, parent]) =>
    `Budget ${budget} exceeds the parent's budget of ${parent} (raw units).`,
  ExpiryExceedsParent: () => "Expiry is later than the parent's. A child can't outlive its parent.",
  ExpiryNotFuture: () => 'Expiry must be in the future.',
  ParentNotBound: () => "The registrar has no binding for this parent, so it can't mint children yet.",
  ParentExpired: () => 'The parent has expired or been revoked.',
  ParentResolverUnset: () => 'The parent has no resolver, so its budget cannot be checked.',
  BadBudgetRecord: () => "The parent's budget record is missing or malformed.",
  NameNotAvailable: () => 'That label is already taken under this parent.',
  InvalidOwner: () => 'Owner address is invalid.',
}

export function explain(error: unknown, who?: string): string {
  if (error instanceof BaseError) {
    if (error.walk((e) => e instanceof UserRejectedRequestError)) return 'You rejected the request in your wallet.'
    const revert = error.walk((e) => e instanceof ContractFunctionRevertedError)
    if (revert instanceof ContractFunctionRevertedError) {
      const name = revert.data?.errorName
      if (name && REASONS[name]) return REASONS[name](revert.data?.args ?? [])
      return `The contract refused this transaction. The connected account probably lacks the role for it${
        who ? `; connect ${who}, which owns this tree` : ''
      }.`
    }
    return error.shortMessage
  }
  return error instanceof Error ? error.message : String(error)
}

export interface Sent {
  hash: Hash
  block: bigint
}

export async function send(request: Parameters<typeof client.simulateContract>[0]): Promise<Sent> {
  const wallet = walletClient()
  await ensureChain(wallet)
  const [account] = await wallet.getAddresses()
  if (!account) throw new Error('Connect a wallet first.')
  const { request: simulated } = await client.simulateContract({ ...request, account } as never)
  const hash = await wallet.writeContract(simulated as never)
  const receipt = await client.waitForTransactionReceipt({ hash })
  if (receipt.status !== 'success') throw new Error(`Transaction ${hash} reverted.`)
  return { hash, block: receipt.blockNumber }
}

interface NodeRef {
  label: string
  registry: string
}

export function revoke(node: NodeRef): Promise<Sent> {
  return send({
    address: getAddress(node.registry.toLowerCase()),
    abi: registryAbi,
    functionName: 'unregister',
    args: [labelhashOf(node.label)],
  })
}

export function renew(node: NodeRef, expiry: bigint): Promise<Sent> {
  return send({
    address: getAddress(node.registry.toLowerCase()),
    abi: registryAbi,
    functionName: 'renew',
    args: [labelhashOf(node.label), expiry],
  })
}

interface RecordTarget {
  name: string
  resolver?: string
}

function recordsCall(target: RecordTarget, records: Array<[string, string]>) {
  if (!target.resolver) throw new Error(`${target.name} has no resolver, so its records can't be written.`)
  const name = dnsEncode(target.name)
  const calls = records.map(([key, value]) =>
    encodeFunctionData({ abi: resolverAbi, functionName: 'setText', args: [name, key, value] }),
  )
  return {
    address: getAddress(target.resolver.toLowerCase()),
    abi: resolverAbi,
    functionName: 'multicall',
    args: [calls],
  } as const
}

export function setRecords(target: RecordTarget, records: Array<[string, string]>): Promise<Sent> {
  return send(recordsCall(target, records))
}

export function setQuarantine(target: RecordTarget, reason: string | null): Promise<Sent> {
  return setRecords(target, [['quarantined', reason && reason.trim() ? reason.trim() : '0']])
}

export interface ChildSpec {
  parent: {
    name: string
    label: string
    registry: string
    subregistry: string
    resolver: string
    records?: Partial<Record<RecordKey, string>>
  }
  label: string
  budget: bigint
  maxPerCall: bigint
  ratePerMinute: bigint
  allowedServices: string[]
  expiry: bigint
}

export type CreateStep = 'mint' | 'records'

const INHERITED: RecordKey[] = [
  'allowedAssets',
  'swapBudget',
  'swapMaxPerCall',
  'quarantineAllows',
  'quarantineMaxPerCall',
  'quarantineSwapMaxPerCall',
]

export async function createChild(spec: ChildSpec, onStep: (step: CreateStep) => void): Promise<Sent[]> {
  if (!config.registrar) throw new Error('No MandateRegistrar is configured. Set VITE_ENS_REGISTRAR.')
  const owner = (await currentAccount()) ?? (await connect())
  const resolver = getAddress(spec.parent.resolver.toLowerCase())
  const inherited = spec.parent.records ?? {}

  const records: Array<[string, string]> = [
    ['budget', spec.budget.toString()],
    ['maxPerCall', spec.maxPerCall.toString()],
    ['ratePerMinute', spec.ratePerMinute.toString()],
    ['allowedServices', spec.allowedServices.join(',')],
    ...INHERITED.filter((key) => (inherited[key] ?? '').trim() !== '').map(
      (key) => [key, inherited[key]!.trim()] as [string, string],
    ),
    ['quarantined', '0'],
  ]
  if (!(inherited.allowedAssets ?? '').trim()) records.push(['allowedAssets', config.assetSymbol])
  const writeRecords = recordsCall({ name: `${spec.label}.${spec.parent.name}`, resolver }, records)

  await client.simulateContract({ ...writeRecords, account: owner } as never)

  onStep('mint')
  const minted = await send({
    address: getAddress(config.registrar.toLowerCase()),
    abi: registrarAbi,
    functionName: 'registerChild',
    args: [
      getAddress(spec.parent.subregistry.toLowerCase()),
      getAddress(spec.parent.registry.toLowerCase()),
      spec.parent.label,
      spec.label,
      owner,
      resolver,
      spec.budget,
      spec.expiry,
    ],
  })

  onStep('records')
  const written = await send(writeRecords)
  return [minted, written]
}

export function toLabel(name: string): string {
  return name
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9-]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 63)
}
