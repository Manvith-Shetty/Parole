# Parole dashboard

The Parole control plane: the agent authority tree, spending, the audit log,
policies, services and settings. React + Vite + Tailwind.

It runs in two modes, switched by the **Demo Mode** toggle in the topbar:

- **Live** (the default once `VITE_ENS_TOP_REGISTRY` is set) — reads the real deployment: the ENSv2 mandate tree on
  Ethereum (Sepolia or mainnet, set by `VITE_ENS_CHAIN_ID`), and every receipt,
  refusal and quarantine change published to the HCS topic on Hedera (testnet
  or mainnet, set by `VITE_HEDERA_NETWORK`). Revoke, restore, create and
  quarantine are real Ethereum transactions signed in your browser wallet.
- **Demo** — built-in sample data and a simulation panel, for walking through
  the product without any network. It is the default when no tree is
  configured (or when `VITE_DEFAULT_MODE=demo`), and every page then carries a
  "Sample data" label in the topbar and a banner saying how to point it at a
  live tree.

## Run it

```bash
npm install
npm run dev          # http://localhost:5173
```

Copy `.env.example` to `.env` and set `VITE_ENS_TOP_REGISTRY` and
`VITE_ENS_REGISTRAR` to the addresses `contracts/script/DeployQuarantine.s.sol`
printed; without them the tree reports itself as not configured. Everything
else defaults to the public Sepolia and Hedera testnet endpoints. Override what
changed and rebuild — `VITE_*` values are baked in at build time. Nothing deployment-specific
is written into `src/`: contract addresses, chain and explorer URLs, RPCs and
their fallbacks, Hedera ids, the asset, the default agent, the service list,
default tasks, Autopilot's shop link and labels, and refresh intervals all come
from `src/lib/config.ts`, which reads `.env.example`'s keys. Network names in
the interface follow `VITE_ENS_CHAIN_ID` and `VITE_HEDERA_NETWORK`.
`scripts/set-record.mjs` reads the same `.env`, so one file points both the
dashboard and the script at a deployment. It never takes a private key: it
prints the `cast send ... --account root` command for your root wallet to sign
(set `ROOT_ADDRESS` to simulate it first):

```bash
node scripts/set-record.mjs sub.agent.root quarantined 0
```

Its RPC comes from `ETH_RPC_URL` (or `SEPOLIA_RPC_URL` on Sepolia, then `VITE_ENS_RPC_URL`).
Pass `--dry-run` with `DEPLOYER_ADDRESS` to check permissions without sending.

## Where live data comes from

| What | Source | Notes |
|---|---|---|
| Agent tree, budgets, expiries, quarantine | Ethereum RPC, straight from the browser | Rebuilt from registry + registrar events from the deploy block, then current state (expiry, resolver, subregistry, text records read through `resolve`) in batched calls — the same walk `crates/mandate` does for the gateway. |
| Payments, refusals, quarantine changes | HCS topic via the Hedera mirror node | The gateway and runner publish to one topic (`kind` tells them apart; unknown kinds are ignored), so the log survives restarts and anyone can replay it. |
| Manifest, in-memory receipts and refusals, spend totals | The gateway, through `/api` | Spend comes from `GET /v1/spent` when the gateway is up, HCS otherwise. |
| Treasury wallet balance | Hedera mirror node | The runner's Hedera wallet, generated from its key file (`PAROLE_KEY_FILE`), is the treasury. `VITE_HEDERA_PAYER_ACCOUNT` only picks which account's balance the dashboard shows; left unset, it shows the treasury the runner reports. |
| Agent accounts and allowances | The runner's `GET /v1/wallets` (`agent_accounts`), the mirror node's token allowances, and `parole.allowance.v1` messages on HCS | With `PAROLE_AGENT_ACCOUNTS=on` (the runner's default) each agent pays from its own Hedera account under a USDC allowance from the treasury. The Wallets page lists each account with its USDC, allowance and status, the agent page shows a "Hedera account" card, and allowance changes appear in the activity feed. With `off`, every agent pays from the treasury and the page says so. Sample data has made-up account ids. |
| Paid requests, Autopilot, Trading | The agent runner, through `/runner` | Optional: only needed to start runs from the dashboard. |

Amounts: on-chain budgets and receipt amounts are raw integers. The dashboard
reads them as USDC (6 decimals — `VITE_ASSET_*`), so a Sepolia tree from
DeployQuarantine, with `100000 / 50000 / 10000` budgets, shows $0.10 / $0.05 /
$0.01 (mainnet: $1.00 / $0.50 / $0.10). Receipts settled in
another asset (e.g. HBAR) are listed with their own unit and never added to
USDC spend.

What the gateway enforces on each payment, at every node up the chain:
active name, quarantine (a quarantined ancestor blocks its children), authority,
`maxPerCall`, `ratePerMinute`, `allowedServices`, `allowedAssets` and expiry.
"Spent" is the gateway ledger's subtree total for that agent.

## Making a paid request

**Run a paid request** (Overview, any agent's page, a service's "Buy with an
agent", or ⌘K) gives an agent a task and follows it through the agent runner
(`cargo run -p agent --bin agent-runner`), which holds the Hedera treasury
and the agents' own accounts: Discover (providers announced on HCS) → Quote (per token) → Authorize
(the policy engine's checklist) → Pay (x402, settled by Blocky402) → Execute →
Result → Audit (the receipt confirmed on the HCS topic). Every failure has its
own state: no provider, over the spend cap, policy denied, insufficient
authority, payment failed, service failed, audit pending.

**Policies → Policy simulator** asks the gateway's policy engine
(`POST /api/v1/authorize`) about a payment that never happens.

The runner has no CORS, so it's reached at `/runner` like the gateway is at
`/api`: `RUNNER_PROXY_TARGET` in dev (default `http://localhost:4030`), and a
`/runner/*` rewrite when deployed. If the runner was started with
`RUNNER_TOKEN`, the dashboard asks for it the first time an action needs it and
keeps it in session storage for that tab; it is never built into the bundle.

**Trading** sends a market read (optionally with untrusted news) to the runner's
`POST /v1/trade` and shows each pass, the on-chain swap or refusal, the ledger
reason, and whether the agent was quarantined on the way.

## Writing to the tree

Revoke, restore, create and quarantine need a browser wallet (MetaMask) on the
configured Ethereum chain, and an account holding the registry and resolver
roles, normally the deployer. Every transaction is simulated before the wallet is
asked to sign, so a missing role or a registrar rule comes back as a readable
reason.

- **Revoke** — one `unregister` on the registry holding the name. Every
  descendant is blocked by the same transaction; nothing loops over children.
- **Restore** — `renew` the name, back to its parent's expiry (90 days at the
  root).
- **Create** — `MandateRegistrar.registerChild` (which checks budget ≤ parent's
  and expiry ≤ parent's on-chain), then one resolver `multicall` of
  `setText(name, key, value)` writing the policy records; swap and quarantine
  limits are inherited from the parent. Only agents with a subregistry and a
  registrar binding (`parentNameFor`) can have children.
- **Quarantine** — one `setText` of the `quarantined` record; `0` clears it.

Every write is followed by a refresh that bypasses the cache and waits for the
transaction's block.

## Deploying

`npm run build` produces a static `dist/`. In a production build the gateway
and the runner are off unless `VITE_GATEWAY_URL` and `VITE_RUNNER_URL` are set.
A static deploy with no backend then makes no `/api` or `/runner` calls. The
checked-in `vercel.json` has only the single-page fallback for that reason.

The gateway sends no CORS headers, so the browser can't call it cross-origin.
There are two ways around that:

**Same-origin proxy (recommended)** — set `VITE_GATEWAY_URL=/api` and
`VITE_RUNNER_URL=/runner`. Tokens stay on the backends: the proxy only
forwards, and admin calls carry the token the user enters. Configure whatever
serves `dist/` to proxy each prefix to its backend, stripping it:

- Vercel (`vercel.json`, listed before the `/(.*)` fallback): `{ "source": "/api/:path*", "destination": "https://your-gateway/:path*" }`
- Netlify (`_redirects`): `/api/*  https://your-gateway/:splat  200`
- Nginx: `location /api/ { rewrite ^/api/(.*)$ /$1 break; proxy_pass https://your-gateway; }`

Do the same for `/runner/*` → the agent runner. Keep `proxy_buffering off` (Nginx)
so its step stream isn't held back until the run ends.

**Direct calls** — set `VITE_GATEWAY_URL=https://your-gateway` at build time,
once the gateway sends CORS headers for your origin.

Or skip the gateway entirely with `VITE_GATEWAY_ENABLED=false` — the tree and
the HCS audit trail are read without it.

In dev, `GATEWAY_PROXY_TARGET` (server-side only, default
`http://localhost:4021`) is where the Vite dev server forwards `/api`.
