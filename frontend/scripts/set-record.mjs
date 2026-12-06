import {
  createPublicClient,
  decodeAbiParameters,
  defineChain,
  encodeFunctionData,
  getAddress,
  http,
  parseAbi,
  toHex,
  zeroHash,
} from 'viem'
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

const [name, key, value] = process.argv.slice(2).filter((a) => a !== '--dry-run')
if (!name || !key || value === undefined) {
  console.error('usage: [ROOT_ADDRESS=0x...] node scripts/set-record.mjs <agent> <key> <value>')
  process.exit(1)
}
if (!KEYS.includes(key)) {
  console.error(`key must be one of: ${KEYS.join(', ')}`)
  process.exit(1)
}
if (env('DEPLOYER_KEY')) {
  console.error('Private keys do not go in env. Unset DEPLOYER_KEY: this script prints a cast command you sign with --account or --ledger.')
  process.exit(1)
}
const rootAddress = env('ROOT_ADDRESS', env('DEPLOYER_ADDRESS'))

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
console.log(`${name} ${key}: ${JSON.stringify(before)} → ${JSON.stringify(value)}  (resolver ${resolver})`)

if (rootAddress) {
  await client.simulateContract({
    account: getAddress(rootAddress.toLowerCase()),
    address: resolver,
    abi: resolverAbi,
    functionName: 'setText',
    args: [dns, key, value],
  })
  console.log(`checked: ${rootAddress} can make this change`)
}
const quote = (v) => `'${String(v).split("'").join(`'"'"'`)}'`
console.log('')
console.log('Sign it with your root wallet (Foundry keystore, or swap --account root for --ledger):')
console.log('')
console.log(`cast send ${resolver} 'setText(bytes,string,string)' ${dns} ${quote(key)} ${quote(value)} --rpc-url ${quote(rpc)} --account root`)
if (explorer) console.log(`\nThen check ${explorer}/address/${resolver}`)
