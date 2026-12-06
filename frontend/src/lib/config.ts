const env: Record<string, unknown> = import.meta.env ?? {}

export type NetworkProfile = 'testnet' | 'mainnet'

const PROFILE_KEY = 'parole.network'

const NETWORK_KEYS = new Set([
  'VITE_ENS_CHAIN_ID',
  'VITE_ENS_CHAIN_NAME',
  'VITE_ENS_NETWORK_LABEL',
  'VITE_ETH_EXPLORER_URL',
  'VITE_ENS_RPC_URL',
  'VITE_ENS_RPC_FALLBACKS',
  'VITE_ENS_FROM_BLOCK',
  'VITE_ENS_TOP_REGISTRY',
  'VITE_ENS_REGISTRAR',
  'VITE_HEDERA_NETWORK',
  'VITE_HEDERA_NETWORK_NAME',
  'VITE_HEDERA_MIRROR_URL',
  'VITE_FACILITATOR_URL',
  'VITE_HCS_TOPIC_ID',
  'VITE_HEDERA_PAYER_ACCOUNT',
  'VITE_ASSET_TOKEN_ID',
  'VITE_GATEWAY_URL',
  'VITE_RUNNER_URL',
  'VITE_SHOP_URL',
])

function plain(key: string): string | undefined {
  const value = env[key]
  return typeof value === 'string' && value.trim() !== '' ? value.trim() : undefined
}

const defaultProfile: NetworkProfile =
  (plain('VITE_NETWORK') ?? plain('VITE_HEDERA_NETWORK') ?? 'testnet') === 'mainnet' ? 'mainnet' : 'testnet'

function storedProfile(): NetworkProfile | undefined {
  try {
    const value = typeof window === 'undefined' ? null : window.localStorage.getItem(PROFILE_KEY)
    return value === 'mainnet' || value === 'testnet' ? value : undefined
  } catch {
    return undefined
  }
}

export const profile: NetworkProfile = storedProfile() ?? defaultProfile

export function switchNetwork(next: NetworkProfile): void {
  try {
    window.localStorage.setItem(PROFILE_KEY, next)
  } catch {
    return
  }
  window.location.reload()
}

function read(key: string, fallback: string): string {
  const scoped = plain(`VITE_${profile.toUpperCase()}_${key.slice('VITE_'.length)}`)
  if (scoped) return scoped
  if (NETWORK_KEYS.has(key) && profile !== defaultProfile) return fallback
  return plain(key) ?? fallback
}

function list(key: string, fallback: string): string[] {
  return read(key, fallback)
    .split(',')
    .map((s) => s.trim())
    .filter(Boolean)
}

function pairs(key: string, fallback: string): Record<string, string> {
  return Object.fromEntries(
    list(key, fallback)
      .map((entry) => entry.split('='))
      .filter((kv) => kv.length === 2)
      .map(([k, v]) => [k.trim(), v.trim()]),
  )
}

interface EnsPreset {
  name: string
  label: string
  explorer: string
  rpc: string
  fallbacks: string
}

const ENS_PRESETS: Record<number, EnsPreset> = {
  1: {
    name: 'Mainnet',
    label: 'Ethereum Mainnet',
    explorer: 'https://etherscan.io',
    rpc: 'https://ethereum-rpc.publicnode.com',
    fallbacks: 'https://eth.drpc.org,https://ethereum-rpc.publicnode.com',
  },
  11155111: {
    name: 'Sepolia',
    label: 'Ethereum Sepolia',
    explorer: 'https://sepolia.etherscan.io',
    rpc: 'https://ethereum-sepolia-rpc.publicnode.com',
    fallbacks: 'https://sepolia.gateway.tenderly.co,https://ethereum-sepolia-rpc.publicnode.com',
  },
}

export type HederaNetwork = 'testnet' | 'mainnet'

interface HederaPreset {
  name: string
  mirror: string
  facilitator: string
  tokenId: string
  topic: string
  payer: string
}

const HEDERA_PRESETS: Record<HederaNetwork, HederaPreset> = {
  testnet: {
    name: 'Hedera Testnet',
    mirror: 'https://testnet.mirrornode.hedera.com',
    facilitator: 'https://api.testnet.blocky402.com',
    tokenId: '0.0.429274',
    topic: '0.0.10494264',
    payer: '',
  },
  mainnet: {
    name: 'Hedera Mainnet',
    mirror: 'https://mainnet.mirrornode.hedera.com',
    facilitator: 'https://api.blocky402.com',
    tokenId: '0.0.456858',
    topic: '',
    payer: '',
  },
}

const ensChainId = Number(read('VITE_ENS_CHAIN_ID', profile === 'mainnet' ? '1' : '11155111'))
const ensPreset: EnsPreset = ENS_PRESETS[ensChainId] ?? {
  name: `Chain ${ensChainId}`,
  label: `Chain ${ensChainId}`,
  explorer: '',
  rpc: '',
  fallbacks: '',
}
const ensChainName = read('VITE_ENS_CHAIN_NAME', ensPreset.name)

const hederaNetwork: HederaNetwork = read('VITE_HEDERA_NETWORK', profile) === 'mainnet' ? 'mainnet' : 'testnet'
const hederaPreset = HEDERA_PRESETS[hederaNetwork]

const topRegistry = read('VITE_ENS_TOP_REGISTRY', '')
const registrar = read('VITE_ENS_REGISTRAR', '')
const treeConfigured = /^0x[0-9a-fA-F]{40}$/.test(topRegistry)

const productionBuild = env.PROD === true
const gatewaySet = read('VITE_GATEWAY_URL', '') !== ''
const runnerSet = read('VITE_RUNNER_URL', '') !== ''

export type DataMode = 'live' | 'demo'

export const config = {
  defaultMode: (read('VITE_DEFAULT_MODE', 'live') !== 'demo' && treeConfigured ? 'live' : 'demo') as DataMode,

  ensChainId,
  ensChainName,
  ensNetworkLabel: read('VITE_ENS_NETWORK_LABEL', ENS_PRESETS[ensChainId] ? ensPreset.label : ensChainName),
  ethExplorerUrl: read('VITE_ETH_EXPLORER_URL', ensPreset.explorer).replace(/\/$/, ''),
  multicall3: read('VITE_MULTICALL3_ADDRESS', '0xca11bde05977b3631167028862be2a173976ca11'),
  ensRpcUrl: read('VITE_ENS_RPC_URL', ensPreset.rpc),
  rpcFallbacks: list('VITE_ENS_RPC_FALLBACKS', ensPreset.fallbacks),
  ensLogWindow: BigInt(read('VITE_ENS_LOG_WINDOW', '45000')),
  topRegistry,
  registrar,
  fromBlock: BigInt(read('VITE_ENS_FROM_BLOCK', '0')),
  treeConfigured,

  hederaNetwork,
  hederaNetworkName: read('VITE_HEDERA_NETWORK_NAME', hederaPreset.name),
  hashscanBaseUrl: read('VITE_HASHSCAN_URL', 'https://hashscan.io').replace(/\/$/, ''),
  mirrorUrl: read('VITE_HEDERA_MIRROR_URL', hederaPreset.mirror).replace(/\/$/, ''),
  facilitatorUrl: read('VITE_FACILITATOR_URL', hederaPreset.facilitator).replace(/\/$/, ''),
  hcsTopicId: read('VITE_HCS_TOPIC_ID', hederaPreset.topic),
  payerAccount: read('VITE_HEDERA_PAYER_ACCOUNT', hederaPreset.payer),
  assetSymbol: read('VITE_ASSET_SYMBOL', 'USDC'),
  assetDecimals: Number(read('VITE_ASSET_DECIMALS', '6')),
  assetTokenId: read('VITE_ASSET_TOKEN_ID', hederaPreset.tokenId),

  gatewayEnabled: read('VITE_GATEWAY_ENABLED', 'true') !== 'false' && (gatewaySet || !productionBuild),
  gatewayUrl: read('VITE_GATEWAY_URL', profile === 'mainnet' ? '/api-mainnet' : '/api').replace(/\/$/, ''),

  pollMs: Number(read('VITE_POLL_MS', '15000')),

  defaultAgent: read('VITE_DEFAULT_AGENT', 'sub.agent.root'),
  services: list('VITE_SERVICES', 'inference,compute,ops,swap'),
  defaultTasks: {
    inference: read('VITE_DEFAULT_TASK_INFERENCE', "Explain Hedera's hashgraph consensus in three sentences."),
    compute: read('VITE_DEFAULT_TASK_COMPUTE', 'Run a Redis cache for 10 minutes.'),
  } as Record<string, string>,
  resourcesPollMs: Number(read('VITE_RESOURCES_POLL_MS', '5000')),

  autopilotPollMs: Number(read('VITE_AUTOPILOT_POLL_MS', '1500')),
  shopUrl: read('VITE_SHOP_URL', ''),
  serviceLabels: pairs('VITE_STACK_SERVICE_LABELS', 'cache=Redis cache,api=Python API,web=Web front end'),
  diagnosisEstimate: Number(read('VITE_AUTOPILOT_DIAGNOSIS_ESTIMATE', '1000')),

  runnerEnabled: read('VITE_RUNNER_ENABLED', 'true') !== 'false' && (runnerSet || !productionBuild),
  runnerUrl: read('VITE_RUNNER_URL', profile === 'mainnet' ? '/runner-mainnet' : '/runner').replace(/\/$/, ''),
}

export const NETWORK_LABEL = {
  'hedera-testnet': HEDERA_PRESETS.testnet.name,
  'hedera-mainnet': HEDERA_PRESETS.mainnet.name,
  ethereum: config.ensNetworkLabel,
} as const

export const liveHederaNetwork = config.hederaNetwork === 'mainnet' ? ('hedera-mainnet' as const) : ('hedera-testnet' as const)

export function roundAsset(value: number, decimals: number = config.assetDecimals): number {
  const scale = 10 ** decimals
  return Math.round(value * scale) / scale
}

export function hashscanUrl(
  kind: 'transaction' | 'topic' | 'account' | 'token' | 'schedule',
  id: string,
  network: string = config.hederaNetwork,
): string {
  const normalized = kind === 'transaction' ? id.replace('@', '-').replace(/\.(\d+)$/, '-$1') : id
  const net = network.includes('mainnet') ? 'mainnet' : 'testnet'
  return `${config.hashscanBaseUrl}/${net}/${kind}/${normalized}`
}

export function etherscanUrl(kind: 'tx' | 'address', id: string): string {
  return `${config.ethExplorerUrl}/${kind}/${id}`
}
