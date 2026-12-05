import {
  createPublicClient,
  createWalletClient,
  decodeAbiParameters,
  defineChain,
  encodeFunctionData,
  getAddress,
  http,
  parseAbi,
  toHex,
  zeroHash,
} from 'viem'
import { privateKeyToAccount } from 'viem/accounts'
import { mainnet, sepolia } from 'viem/chains'

try {
  process.loadEnvFile(new URL('../.env', import.meta.url))
} catch {
  void 0
}
const env = (key, fallback = '') => (process.env[key] || '').trim() || fallback

const KEYS = [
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
]

const dryRun = process.argv.includes('--dry-run')
const [name, key, value] = process.argv.slice(2).filter((a) => a !== '--dry-run')
if (!name || !key || value === undefined) {
  console.error('usage: DEPLOYER_KEY=0x... node scripts/set-record.mjs <agent> <key> <value> [--dry-run]')
  process.exit(1)
}
if (!KEYS.includes(key)) {
  console.error(`key must be one of: ${KEYS.join(', ')}`)
  process.exit(1)
}
const pk = env('DEPLOYER_KEY')
const dryRunAddress = env('DEPLOYER_ADDRESS')
if (!pk && !(dryRun && dryRunAddress)) {
  console.error(
    dryRun
      ? 'Set DEPLOYER_KEY, or DEPLOYER_ADDRESS for a dry run (the account that owns the tree).'
      : 'Set DEPLOYER_KEY (the account that owns the tree).',
  )
  process.exit(1)
}

const chainId = Number(env('VITE_ENS_CHAIN_ID', String(sepolia.id)))
const presets = {
  [mainnet.id]: { chain: mainnet, rpc: 'https://ethereum-rpc.publicnode.com', explorer: 'https://etherscan.io' },
  [sepolia.id]: { chain: sepolia, rpc: 'https://ethereum-sepolia-rpc.publicnode.com', explorer: 'https://sepolia.etherscan.io' },
}
const preset = presets[chainId]
const sepoliaRpc = chainId === sepolia.id ? env('SEPOLIA_RPC_URL') : ''
const rpc = env('ETH_RPC_URL', sepoliaRpc || env('ENS_RPC_URL', env('VITE_ENS_RPC_URL', preset?.rpc ?? '')))
if (!rpc) {
  console.error(`No RPC for chain ${chainId}. Set ETH_RPC_URL.`)
  process.exit(1)
}
const topRaw = env('ENS_TOP_REGISTRY', env('VITE_ENS_TOP_REGISTRY'))
if (!/^0x[0-9a-fA-F]{40}$/.test(topRaw)) {
  console.error('Set ENS_TOP_REGISTRY (or VITE_ENS_TOP_REGISTRY) to the top registry DeployQuarantine printed.')
  process.exit(1)
}
const top = getAddress(topRaw.toLowerCase())
const chain =
  preset?.chain ??
  defineChain({
    id: chainId,
    name: env('VITE_ENS_CHAIN_NAME', `chain ${chainId}`),
    nativeCurrency: { name: 'Ether', symbol: 'ETH', decimals: 18 },
    rpcUrls: { default: { http: [rpc] } },
  })
const explorer = env('VITE_ETH_EXPLORER_URL', preset?.explorer ?? '').replace(/\/$/, '')

const registryAbi = parseAbi([
  'function getSubregistry(string label) view returns (address)',
  'function getResolver(string label) view returns (address)',
])
const resolverAbi = parseAbi([
  'function setText(bytes name, string key, string value)',
  'function resolve(bytes name, bytes data) view returns (bytes)',
])
const textAbi = parseAbi(['function text(bytes32 node, string key) view returns (string)'])

const dnsEncode = (dotted) => {
  const bytes = []
  for (const label of dotted.split('.').filter(Boolean)) {
    const encoded = new TextEncoder().encode(label)
    bytes.push(encoded.length, ...encoded)
  }
  bytes.push(0)
  return toHex(new Uint8Array(bytes))
}

const readText = async (resolver, dns, k) => {
  const raw = await client.readContract({
    address: resolver,
    abi: resolverAbi,
    functionName: 'resolve',
    args: [dns, encodeFunctionData({ abi: textAbi, functionName: 'text', args: [zeroHash, k] })],
  })
  if (!raw || raw.length < 130) return ''
  return decodeAbiParameters([{ type: 'string' }], raw)[0]
}

const client = createPublicClient({ chain, transport: http(rpc) })
const account = pk ? privateKeyToAccount(pk.startsWith('0x') ? pk : `0x${pk}`) : { address: getAddress(dryRunAddress.toLowerCase()) }

const labels = name.split('.')
let registry = top
for (let i = labels.length - 1; i > 0; i--) {
  registry = await client.readContract({ address: registry, abi: registryAbi, functionName: 'getSubregistry', args: [labels[i]] })
  if (/^0x0+$/.test(registry)) throw new Error(`${labels.slice(i).join('.')} has no subregistry`)
}
const resolver = await client.readContract({ address: registry, abi: registryAbi, functionName: 'getResolver', args: [labels[0]] })
if (/^0x0+$/.test(resolver)) throw new Error(`${name} has no resolver`)

const dns = dnsEncode(name)
const before = await readText(resolver, dns, key)
console.log(`${name} ${key}: ${JSON.stringify(before)} → ${JSON.stringify(value)}  (resolver ${resolver}, signer ${account.address})`)

const { request } = await client.simulateContract({
  account: account.address,
  address: resolver,
  abi: resolverAbi,
  functionName: 'setText',
  args: [dns, key, value],
})
if (dryRun) {
  console.log('dry run: this account can make the change. Run again with DEPLOYER_KEY to send it.')
  process.exit(0)
}
const wallet = createWalletClient({ account, chain, transport: http(rpc) })
const hash = await wallet.writeContract({ ...request, account })
console.log(`sent ${hash}, waiting…`)
const receipt = await client.waitForTransactionReceipt({ hash })
if (receipt.status !== 'success') throw new Error(`reverted: ${hash}`)
const after = await readText(resolver, dns, key)
console.log(`done: ${explorer ? `${explorer}/tx/${hash}` : hash}  (now ${JSON.stringify(after)})`)
