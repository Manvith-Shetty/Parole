const env: Record<string, unknown> = import.meta.env ?? {}

function read(key: string, fallback: string): string {
  const value = env[key]
  return typeof value === 'string' && value.trim() !== '' ? value.trim() : fallback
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

const hederaNetwork = read('VITE_HEDERA_NETWORK', 'testnet') as 'testnet' | 'mainnet'

export type DataMode = 'live' | 'demo'

export const config = {
  defaultMode: (read('VITE_DEFAULT_MODE', 'live') === 'demo' ? 'demo' : 'live') as DataMode,

  ensChainId: Number(read('VITE_ENS_CHAIN_ID', '11155111')),
  ensChainName: read('VITE_ENS_CHAIN_NAME', 'Sepolia'),
  ethExplorerUrl: read('VITE_ETH_EXPLORER_URL', 'https://sepolia.etherscan.io').replace(/\/$/, ''),
  multicall3: read('VITE_MULTICALL3_ADDRESS', '0xca11bde05977b3631167028862be2a173976ca11'),
  sepoliaRpcUrl: read('VITE_SEPOLIA_RPC_URL', 'https://ethereum-sepolia-rpc.publicnode.com'),
  rpcFallbacks: list(
    'VITE_SEPOLIA_RPC_FALLBACKS',
    'https://sepolia.gateway.tenderly.co,https://ethereum-sepolia-rpc.publicnode.com',
  ),
  ensLogWindow: BigInt(read('VITE_ENS_LOG_WINDOW', '45000')),
  topRegistry: read('VITE_ENS_TOP_REGISTRY', '0x51d32dfa5baf7e3e1d718fdd37d0c346c5ba7838'),
  registrar: read('VITE_ENS_REGISTRAR', '0x33699c74f777c581db3b9c7079d87b778cae2312'),
  fromBlock: BigInt(read('VITE_ENS_FROM_BLOCK', '11684263')),

  hederaNetwork,
  hederaNetworkName: read('VITE_HEDERA_NETWORK_NAME', hederaNetwork === 'mainnet' ? 'Hedera Mainnet' : 'Hedera Testnet'),
  hashscanBaseUrl: read('VITE_HASHSCAN_URL', 'https://hashscan.io').replace(/\/$/, ''),
  mirrorUrl: read('VITE_HEDERA_MIRROR_URL', 'https://testnet.mirrornode.hedera.com'),
  hcsTopicId: read('VITE_HCS_TOPIC_ID', '0.0.10494264'),
  payerAccount: read('VITE_HEDERA_PAYER_ACCOUNT', '0.0.10499031'),
  assetSymbol: read('VITE_ASSET_SYMBOL', 'USDC'),
  assetDecimals: Number(read('VITE_ASSET_DECIMALS', '6')),
  assetTokenId: read('VITE_ASSET_TOKEN_ID', '0.0.429274'),

  gatewayEnabled: read('VITE_GATEWAY_ENABLED', 'true') !== 'false',
  gatewayUrl: read('VITE_GATEWAY_URL', '/api').replace(/\/$/, ''),

  pollMs: Number(read('VITE_POLL_MS', '15000')),

  defaultAgent: read('VITE_DEFAULT_AGENT', 'sub.agent.root'),
  services: list('VITE_SERVICES', 'inference,compute,ops,data'),
  defaultTasks: {
    inference: read('VITE_DEFAULT_TASK_INFERENCE', "Explain Hedera's hashgraph consensus in three sentences."),
    compute: read('VITE_DEFAULT_TASK_COMPUTE', 'Run a Redis cache for 10 minutes.'),
  } as Record<string, string>,
  resourcesPollMs: Number(read('VITE_RESOURCES_POLL_MS', '5000')),

  autopilotPollMs: Number(read('VITE_AUTOPILOT_POLL_MS', '1500')),
  shopUrl: read('VITE_SHOP_URL', ''),
  serviceLabels: pairs('VITE_STACK_SERVICE_LABELS', 'cache=Redis cache,api=Python API,web=Web front end'),
  diagnosisEstimate: Number(read('VITE_AUTOPILOT_DIAGNOSIS_ESTIMATE', '1000')),

  runnerEnabled: read('VITE_RUNNER_ENABLED', 'true') !== 'false',
  runnerUrl: read('VITE_RUNNER_URL', '/runner'),
  runnerToken: read('VITE_RUNNER_TOKEN', ''),
}

export function hashscanUrl(
  kind: 'transaction' | 'topic' | 'account' | 'token',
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
