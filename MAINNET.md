# Running Leash on mainnet

Leash spans two mainnets:

| Part | Chain | What lives there |
| --- | --- | --- |
| Mandate tree | Ethereum mainnet | ENSv2 registries and resolvers for `root`, `agent.root`, `sub.agent.root` |
| Swap enforcement | Ethereum mainnet | `LeashLedger`, two `LeashAccount`s, Uniswap Trading API |
| Payments | Hedera mainnet | x402 in USDC `0.0.456858`, settled by Blocky402 (`https://api.blocky402.com`) |
| Audit trail | Hedera mainnet | one HCS topic for receipts, refusals, quarantines and announcements |

Checked on a local fork of Ethereum mainnet: the fork test suite (8 of 8), a
full broadcast of the deploy script, the Rust guard and watcher against that
tree, the gateway in mainnet mode (unsigned and wrongly signed payments
refused, a signed one gets a 402 for mainnet USDC with Blocky402's mainnet fee
payer), and the dashboard reading every record. Nothing has been broadcast to
the real mainnet. That step needs your keys and your money.

## 1. What you need

Ethereum (fresh keys, one per role):

| Key | Funds | Used for |
| --- | --- | --- |
| deployer | about 0.1 ETH | one deploy, about 13.6M gas (0.08 ETH at 6 gwei). It owns the tree, so keep it offline afterwards |
| watcher | 0.005 ETH | writes the `quarantined` record. It can't touch any other record |
| trader | 0.01 ETH | sends swaps from the trader `LeashAccount` |
| signer per agent | none | signs each payment so a stolen runner token can't spend as that name |

Plus some USDC sent to the trader `LeashAccount` after the deploy (5 USDC is
plenty, since the leaf can swap at most 1 USDC per call).

Hedera:

| Account | Needs |
| --- | --- |
| operator | a few HBAR. It creates the HCS topic and pays for each message (about $0.0001) |
| agent wallet | associated with USDC `0.0.456858`, holding a few USDC, and a little HBAR |
| provider `PAYMENT_ACCOUNT_ID` | associated with USDC `0.0.456858` |

Other:

- a Uniswap Trading API key from https://developers.uniswap.org
- two random secrets: `ADMIN_TOKEN` for the gateway and `RUNNER_TOKEN` for the
  runner (`openssl rand -hex 32`)

## 2. Deploy the tree and the accounts

```sh
cd contracts
export ETH_RPC_URL=https://ethereum-rpc.publicnode.com
export DEPLOYER_KEY=0x...
export WATCHER_ADDRESS=0x...
export TRADER_ADDRESS=0x...
export FIXER_ADDRESS=0x...
export SUB_SIGNER=0x...
export AGENT_SIGNER=0x...

forge test --match-contract LeashTreeFork --fork-url $ETH_RPC_URL
forge script script/DeployQuarantine.s.sol --rpc-url $ETH_RPC_URL
forge script script/DeployQuarantine.s.sol --rpc-url $ETH_RPC_URL --broadcast --slow
```

The dry run (second command) prints the addresses it will create. Keep the
output of the real run:

| Printed as | Goes into |
| --- | --- |
| `Deployed from block` | `VITE_ENS_FROM_BLOCK` (frontend; without it the dashboard scans from block 0) |
| `TopRegistry (holds root)` | `MANDATE_REGISTRY_ADDRESS` (gateway, runner) and `VITE_ENS_TOP_REGISTRY` (frontend) |
| `MandateRegistrar` | `VITE_ENS_REGISTRAR` (frontend) |
| `LeashLedger` | `LEASH_LEDGER` (runner) |
| `LeashAccount sub.agent.root (trader)` | `LEASH_ACCOUNT` (runner) |

If the broadcast stops partway (35 transactions), run the same command again
with `--resume` instead of starting over.

Then fund the trader account with USDC and check it from the outside, as in
[contracts/DEPLOY.md](contracts/DEPLOY.md) section 3.

Mainnet limits written by the script (USDC, 6 decimals):

| Record | root | agent.root | sub.agent.root |
| --- | --- | --- | --- |
| `budget` (Hedera payments) | 1.00 | 0.50 | 0.10 |
| `swapBudget` | 20 | 10 | 5 |
| `swapMaxPerCall` | 5 | 2 | 1 |
| `quarantineMaxPerCall` | 0.005 | 0.005 | 0.005 |
| `quarantineSwapMaxPerCall` | 0.50 | 0.50 | 0.50 |
| `allowedServices` | inference, compute, ops, swap | inference, compute, ops, swap | inference, swap |

Raise any of them later with `setText` from the deployer. A child can never be
minted with more budget than its parent.

## 3. Hedera

```sh
cd crates/gateway
cp .env.mainnet.example .env
cargo run --release --bin create-topic
```

Put the printed `HCS_TOPIC_ID` in both `.env` files. The topic only accepts
messages signed by the operator key, so give the runner the same
`HEDERA_OPERATOR_ID` and `HEDERA_OPERATOR_KEY` (it uses them only to record
quarantines). Associate USDC with any
account that doesn't have it yet:

```sh
cd crates/agent
HEDERA_NETWORK=mainnet TOKEN_ID=0.0.456858 cargo run --release --bin associate-token
```

## 4. Gateway and runner

Fill `crates/gateway/.env` from `.env.mainnet.example` and
`crates/agent/.env` from its `.env.mainnet.example`. Generate the secrets
yourself (`openssl rand -hex 32`): `ADMIN_TOKEN` on the gateway (and the same
value as `GATEWAY_ADMIN_TOKEN` on the runner), and `RUNNER_TOKEN`. Both
services refuse to start on mainnet without them. Then:

```sh
docker build -f Dockerfile.gateway -t leash-gateway .
docker build -f Dockerfile.runner -t leash-runner .
docker run --env-file crates/gateway/.env -p 4021:4021 leash-gateway
docker run --env-file crates/agent/.env -p 4030:4030 leash-runner
```

On Railway, make one service per Dockerfile and paste the same variables.

On mainnet the code adds these guards by itself:

- the gateway won't start with `MANDATE_MODE=mock`, and the runner won't start
  without `RUNNER_TOKEN`
- every payment needs the agent's signature (the same as `LEASH_REQUIRE_SIGNER=1`)
- admin routes (container stop, chaos, mock mandates) are refused until `ADMIN_TOKEN` is set
- the facilitator and mirror default to their mainnet URLs
- the trader uses mainnet USDC and WETH, refuses to run if the RPC's chain isn't
  `UNISWAP_CHAIN_ID`, simulates every swap first, and never trades more than
  `TRADE_MAX_USDC`
- if a quarantine write fails, the tainted step is skipped rather than run
  with full authority

## 5. Frontend

Copy `frontend/.env.mainnet.example` to `frontend/.env.production` and fill in
`VITE_ENS_TOP_REGISTRY`, `VITE_ENS_REGISTRAR`, `VITE_ENS_FROM_BLOCK`,
`VITE_HCS_TOPIC_ID` and `VITE_HEDERA_PAYER_ACCOUNT`. Point the two rewrites in
`frontend/vercel.json` at your gateway and runner, then deploy to Vercel.
The admin token is never built into the bundle. The page asks for it and keeps
it for the browser session only.

## 6. First run, smallest amounts

1. `GET /v1/spent` on the gateway returns zeros.
2. Run one paid request from the dashboard. The receipt shows up on HashScan
   and on the HCS topic.
3. Run one trade of 0.10 USDC (`POST /v1/trade` on the runner). The tx shows up on
   Etherscan, and `LeashLedger.spent` goes up at every level.
4. Run the quarantine demo. The watcher writes `quarantined` on `sub.agent.root`,
   the next large payment and swap are refused, and the record is cleared after.

## 7. Kill switches

| Need | Do |
| --- | --- |
| stop one agent | the watcher sets `quarantined` on its name |
| stop everything | `cast send $TOP 'unregister(uint256)' $(cast keccak root) --private-key $DEPLOYER_KEY` |
| stop trades only | `LeashAccount.setTarget(proxy, 0)` from the deployer, or remove `swap` from `allowedServices` |
| stop a rented container | `POST /v1/resources/{id}/stop` on the gateway with the admin token |
| stop paying at all | stop the runner service; the agent wallet only spends through it |
