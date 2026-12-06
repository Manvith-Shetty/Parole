# Running Parole on mainnet

Parole spans two mainnets:

| Part | Chain | What lives there |
| --- | --- | --- |
| Mandate tree | Ethereum mainnet | ENSv2 registries and resolvers for `root`, `agent.root`, `sub.agent.root` |
| Swap enforcement | Ethereum mainnet | `ParoleLedger`, two `ParoleAccount`s, Uniswap Trading API |
| Optional pool-side check | Ethereum mainnet | `ParoleHook` and one hooked USDC/WETH v4 pool (section 9) |
| Payments | Hedera mainnet | x402 in USDC `0.0.456858`, settled by Blocky402 (`https://api.blocky402.com`); a treasury plus one account per agent |
| Audit trail | Hedera mainnet | one HCS topic for receipts, refusals, quarantines, parole releases and announcements |

Checked on a local fork of Ethereum mainnet: the fork test suite (10 of 10), a
full broadcast of the deploy script, the Rust guard and watcher against that
tree, the gateway in mainnet mode (unsigned and wrongly signed payments
refused, a signed one gets a 402 for mainnet USDC with Blocky402's mainnet fee
payer), and the dashboard reading every record (that run was before the
`agent-context` record was added). The same fork run covered the
key-free setup: deploy with no private key in env, then one "Authorize" from
the Wallets page. Also on local mainnet forks: the hook fork suite (15 of 15),
`DeployHook` and `HookDemo` (section 9), and `scripts/fork-e2e.sh`, which runs
live Trading API answers through `ParoleAccount`. Nothing has been broadcast to
the real mainnet, and nothing has run on Hedera mainnet. That step needs your
wallet and your money.

## 1. What you need

No private key goes into any `.env` file. Your browser wallet (MetaMask or any
extension) is root: it deploys the tree and approves everything from the
dashboard. Every other wallet is created by Parole itself, from one seed in a
key file on the server (`PAROLE_KEY_FILE`, `/data/keys.json` in Docker). The
services refuse to start if `HEDERA_PRIVATE_KEY`, `HEDERA_OPERATOR_KEY`,
`AGENT_KEY(S)`, `WATCHER_KEY`, `TRADER_KEY` or `DEPLOYER_KEY` is set.

| Wallet | Who holds it | Funds |
| --- | --- | --- |
| root | your browser wallet | about 0.1 ETH for the deploy (about 15.0M gas padded, 11.5M expected, 35 transactions) plus a few approvals |
| watcher | Parole key file | 0.005 ETH, sent from the Wallets page. It can only write `quarantined` |
| trader | Parole key file | 0.01 ETH, sent from the Wallets page |
| signer per agent | Parole key file | none |
| runner Hedera wallet (the treasury) | Parole key file | a few HBAR for itself plus `PAROLE_AGENT_HBAR` (2) per agent, then all the USDC `0.0.456858` the agents may spend |
| one Hedera account per agent | Parole key file | none from you: the runner opens and funds them from the treasury |
| gateway Hedera wallet | Parole key file | a few HBAR (pays about $0.0001 per HCS message) |
| provider `PAYMENT_ACCOUNT_ID` | you | associated with USDC `0.0.456858` |

Plus some USDC sent to the trader `ParoleAccount` after the deploy (5 USDC is
plenty, since the leaf can swap at most 1 USDC per call).

Other:

- a Uniswap Trading API key from https://developers.uniswap.org
- an AI provider: a Claude, OpenAI or Hugging Face key, or any
  OpenAI-compatible server. It is entered in the dashboard, not in env
- two random secrets: `ADMIN_TOKEN` for the gateway and `RUNNER_TOKEN` for the
  runner (`openssl rand -hex 32`)

Run the whole flow on testnet first: the dashboard has a Testnet / Mainnet
switch in the top bar, and each network keeps its own gateway, runner and
tokens.

## 2. Deploy the tree and the accounts

Import your root wallet into Foundry's keystore once (or use a Ledger), so the
key never sits in a shell variable:

```sh
cast wallet import root --interactive
cd contracts
export ETH_RPC_URL=https://ethereum-rpc.publicnode.com
forge test --match-contract ParoleTreeFork --fork-url $ETH_RPC_URL
forge script script/DeployQuarantine.s.sol --rpc-url $ETH_RPC_URL --account root
forge script script/DeployQuarantine.s.sol --rpc-url $ETH_RPC_URL --account root --broadcast --slow
```

Use `--ledger` instead of `--account root` for a hardware wallet. The deploying
account owns the tree, so it must be the same wallet you connect in the
dashboard. The watcher, trader and signers start as that account and are
swapped for the generated wallets in step 4.

The dry run prints the addresses it will create. Keep the output of the real
run:

| Printed as | Goes into |
| --- | --- |
| `Deployed from block` | `VITE_ENS_FROM_BLOCK` (frontend; without it the dashboard scans from block 0) |
| `TopRegistry (holds root)` | `MANDATE_REGISTRY_ADDRESS` (gateway, runner) and `VITE_ENS_TOP_REGISTRY` (frontend) |
| `MandateRegistrar` | `VITE_ENS_REGISTRAR` (frontend) |
| `ParoleLedger` | `PAROLE_LEDGER` (runner) |
| `ParoleAccount sub.agent.root (trader)` | `PAROLE_ACCOUNT` (runner) |

If the broadcast stops partway (35 transactions), run the same command again
with `--resume` instead of starting over.

Mainnet limits written by the script (USDC, 6 decimals):

| Record | root | agent.root | sub.agent.root |
| --- | --- | --- | --- |
| `budget` (Hedera payments) | 1.00 | 0.50 | 0.10 |
| `swapBudget` | 20 | 10 | 5 |
| `swapMaxPerCall` | 5 | 2 | 1 |
| `quarantineMaxPerCall` | 0.005 | 0.005 | 0.005 |
| `quarantineSwapMaxPerCall` | 0.50 | 0.50 | 0.50 |
| `allowedServices` | inference, compute, ops, swap | inference, compute, ops, swap | inference, swap |

Raise any of them later with `setText` from root. A child can never be minted
with more budget than its parent.

Each name also gets an ENSIP-26 `agent-context` text record: plain text that
says what the name is, which `ParoleAccount` it goes with (fixer on
`agent.root`, trader on `sub.agent.root`) and that the watcher can shrink its
limits. It names no amounts, so it stays true if you change the limits.

## 3. Gateway and runner

Fill `crates/gateway/.env` from `.env.mainnet.example` and
`crates/agent/.env` from its `.env.mainnet.example`. Set `ADMIN_TOKEN` on the
gateway (and the same value as `GATEWAY_ADMIN_TOKEN` on the runner), and
`RUNNER_TOKEN`. Both services refuse to start on mainnet without them.
`PAROLE_RELEASE_SECS` (default 900, 0 = off): each quarantine books a Hedera
scheduled transaction paid by the runner wallet; not yet run on a live
network. `PAROLE_AGENT_ACCOUNTS` (default `on`) gives each agent its own
Hedera account under a USDC allowance from the runner wallet; `off` makes
every agent pay from the runner wallet. `PAROLE_AGENT_HBAR` (default 2) is the
HBAR each new agent account gets. Not yet run on a live network. Then:

```sh
docker build -f Dockerfile.gateway -t parole-gateway .
docker build -f Dockerfile.runner -t parole-runner .
docker run --env-file crates/gateway/.env -v parole-gateway-data:/data -p 4021:4021 parole-gateway
docker run --env-file crates/agent/.env -v parole-runner-data:/data -p 4030:4030 parole-runner
```

Each service creates its key file in `/data` on first start. Keep that volume:
it is the only copy of the generated wallets, and the AI provider settings
(`/data/ai.json`) live next to it. Back it up like any other wallet. On
Railway, make one service per Dockerfile, attach a volume at `/data`, and
paste the same variables.

## 4. Authorize the generated wallets (dashboard, Wallets page)

Open the dashboard, switch the top bar to Mainnet, connect your root wallet
and go to Wallets:

1. "Authorize" signs, from root: the `signer` record on each agent name, the
   watcher role on each resolver (older watchers are revoked), the trader on
   the `ParoleAccount`, and the ETH for the watcher's and trader's gas. Every
   row turns green once it is on chain.
2. Send a few HBAR to each Hedera wallet shown (the runner's treasury and the
   gateway) from any Hedera wallet or exchange. Hedera creates the account on
   arrival; Parole then opens it to USDC by itself. Send USDC to the treasury
   after that. Fund only the treasury: the runner then opens one account per
   agent (`AGENT_NAMES` plus the Autopilot and trader agents, three with the
   template), sends each `PAROLE_AGENT_HBAR`, and sets each agent's USDC
   allowance to its ENS `budget`. The Wallets page lists every agent account
   with its allowance and status; wait until they show ready. With the
   mainnet limits that is 6 HBAR for three agents, and allowances of 1.00,
   0.50 and 0.10 USDC.
3. "Create topic" makes the HCS topic, writable by the gateway and the runner.
   Put the printed topic in `HCS_TOPIC_ID` on both services and
   `VITE_HCS_TOPIC_ID` on the frontend, then restart them.

Then fund the trader account with USDC and check it from the outside, as in
[contracts/DEPLOY.md](contracts/DEPLOY.md) section 3.

## 5. AI provider (dashboard, Settings page)

Pick Claude, OpenAI, Hugging Face or Custom (any OpenAI-compatible server),
paste the key, choose the model, and connect. The key and model are checked
first, then saved on the runner and the gateway next to their key files, and
used at once without a restart. The page only ever shows the last four
characters. Connecting needs the service's admin token; without
`ADMIN_TOKEN` / `RUNNER_TOKEN` the services refuse to take a key at all.
Claude defaults to `claude-opus-5-5`; Sonnet and Haiku are one click away.
`HF_TOKEN` or `OPENAI_BASE_URL` in env still work as a fallback when nothing is
saved from the dashboard.

On mainnet the code adds these guards by itself:

- the gateway won't start with `MANDATE_MODE=mock`, and the runner won't start
  without `RUNNER_TOKEN`
- no service starts with a private key in its environment
- every payment needs the agent's signature (the same as `PAROLE_REQUIRE_SIGNER=1`)
- admin routes (container stop, chaos, mock mandates, topic, AI keys) are refused until `ADMIN_TOKEN` is set
- the facilitator and mirror default to their mainnet URLs
- the trader uses mainnet USDC and WETH, refuses to run if the RPC's chain isn't
  `UNISWAP_CHAIN_ID`, simulates every swap first, and never trades more than
  `TRADE_MAX_USDC`
- if a quarantine write fails, the tainted step is skipped rather than run
  with full authority

## 6. Frontend

Copy `frontend/.env.mainnet.example` to `frontend/.env.production` and fill in
`VITE_ENS_TOP_REGISTRY`, `VITE_ENS_REGISTRAR`, `VITE_ENS_FROM_BLOCK`,
`VITE_HCS_TOPIC_ID` and `VITE_HEDERA_PAYER_ACCOUNT`. Fill the `VITE_TESTNET_*`
lines too if the same build should switch to testnet. A production build
leaves the gateway and runner off unless `VITE_GATEWAY_URL` and
`VITE_RUNNER_URL` are set, so set them to `/api-mainnet` and `/runner-mainnet`
(and the `VITE_TESTNET_*` ones to `/api` and `/runner`). `frontend/vercel.json`
now has only the page fallback, so add rewrites above it that send those paths
to your gateways and runners, then deploy to Vercel. Admin tokens are never built into the bundle. The page asks for them
and keeps them for the browser session only.

## 7. First run, smallest amounts

1. `GET /v1/spent` on the gateway returns zeros.
2. Run one paid request from the dashboard. The receipt shows up on HashScan
   and on the HCS topic.
3. Run one trade of 0.10 USDC (`POST /v1/trade` on the runner). The tx shows up on
   Etherscan, and `ParoleLedger.spent` goes up at every level.
4. Run the quarantine demo. The watcher writes `quarantined` on `sub.agent.root`,
   the next large payment and swap are refused, and the record is cleared after.

## 8. Kill switches

| Need | Do |
| --- | --- |
| stop one agent | the watcher sets `quarantined` on its name |
| stop everything | `cast send $TOP 'unregister(uint256)' $(cast keccak root) --account root` |
| stop trades only | `ParoleAccount.setTarget(proxy, 0)` from root, or remove `swap` from `allowedServices` |
| stop a rented container | `POST /v1/resources/{id}/stop` on the gateway with the admin token |
| limit one agent's Hedera spending | quarantine it: its allowance shrinks to `quarantineMaxPerCall` (USDC it already pulled stays in its account) |
| stop paying at all | stop the runner service; the treasury and agent keys only spend through it |

## 9. Optional: the Uniswap v4 hook

`ParoleHook` adds a hooked USDC/WETH v4 pool that only Parole agents may trade
(see the README's ParoleHook section). The agent runner does not trade there:
it trades through the Trading API, and the hook can't see agents behind the
API's approval proxy. `HookDemo.s.sol` shows the hook working with direct
Universal Router swaps. Every step below was run only on local mainnet and
Sepolia forks. Do Sepolia first.

Before you start:

- the tree from section 2 is deployed, and you have `PAROLE_LEDGER` and
  `PAROLE_ACCOUNT` from it
- `--sender` is required on every step, next to `--account root` (or
  `--ledger`). The scripts refuse to run without it, and `INIT_POOL=true`
  needs the hook owner to be the sender
- `swap` and `refused` must be sent by the trader on `PAROLE_ACCOUNT`, so
  run this section while root is still the trader: after section 2 and before
  "Authorize" in section 4 (which hands the trader role to the generated
  wallet, whose key `forge` can't use), or on a second tree deployed with
  another `TREE_VERSION`
- seeding pulls USDC and WETH (not ETH) from root, so wrap some ETH first

Run from `contracts/` in a POSIX shell. Sepolia:

```sh
export ETH_RPC_URL=https://ethereum-sepolia-rpc.publicnode.com
export ROOT=0xYourRootAddress
export PAROLE_LEDGER=0x... PAROLE_ACCOUNT=0x...
cast send 0xfFf9976782d46CC05630D1f6eBAb18b2324d6B14 'deposit()' --value 0.01ether --rpc-url $ETH_RPC_URL --account root

INIT_POOL=true SEED_USDC=10000000 POOL_SQRT_PRICE_X96=2117461710800167449905895362964556 \
  forge script script/DeployHook.s.sol --rpc-url $ETH_RPC_URL --account root --sender $ROOT --broadcast --slow
export HOOK=0x...

STEP=fund forge script script/HookDemo.s.sol --rpc-url $ETH_RPC_URL --account root --sender $ROOT --broadcast
STEP=swap forge script script/HookDemo.s.sol --rpc-url $ETH_RPC_URL --account root --sender $ROOT --broadcast
STEP=quarantine REASON=news:pump forge script script/HookDemo.s.sol --rpc-url $ETH_RPC_URL --account root --sender $ROOT --broadcast
STEP=refused forge script script/HookDemo.s.sol --rpc-url $ETH_RPC_URL --sender $ROOT
STEP=clear forge script script/HookDemo.s.sol --rpc-url $ETH_RPC_URL --account root --sender $ROOT --broadcast
```

| Step | What to expect |
| --- | --- |
| `DeployHook` | `ParoleHook 0x…` (put it in `HOOK`), the `Trusted router` lines, the pool id and `Full-range position token id` |
| `fund` | root sends `FUND_USDC` to the account; leave it unset so it defaults to 2 × `AMOUNT_IN`, enough for `swap` and the simulated swap in `clear` |
| `swap` | `MandateHeld emitted by the hook` with the USDC value |
| `quarantine` | `quarantined now news:pump`, and the ledger check says Quarantined |
| `refused` | no transaction: it simulates the swap and decodes `RouterFailed`, then the hook's `AgentQuarantined(account, "sub.agent.root", "news:pump")`, and prints a `cast call` and a `cast decode-error` to reproduce it |
| `clear` | `quarantined now 0`, and a simulated swap passes the hook again |

Sepolia has no WETH price feed, so the pool price is passed in
(`POOL_SQRT_PRICE_X96` above is about $1400 per ETH) and the account's loss
check is off there. `AMOUNT_IN` defaults to 6 USDC on Sepolia because the
quarantine cap there is 5 USDC; root needs about 22 USDC (10 seed, 12 fund)
and 0.0072 WETH.

Mainnet: the same commands with `ETH_RPC_URL=https://ethereum-rpc.publicnode.com`,
no `POOL_SQRT_PRICE_X96` (the Chainlink feed sets the price), mainnet WETH
for the wrap, and a larger seed (below). `AMOUNT_IN`
defaults to 1 USDC, and `refused` needs it above the 0.50 USDC quarantine
cap. The seed must be large enough for the account's 3% loss check against
Chainlink: on a fork, with a 100 USDC seed, the first 1 USDC swap lost about
1% and the second about 2.98%. The simulated swap in `clear` is that second
swap, so it may print `LossTooHigh` from the account's loss check instead of
"passes the hook again"; that is not the hook refusing. By pool arithmetic
(not run on a fork), a small seed such as `SEED_USDC=10000000` would make the
first 1 USDC swap lose about 9% and revert with `LossTooHigh`. Use the
fork-tested seed:

```sh
export ETH_RPC_URL=https://ethereum-rpc.publicnode.com
cast send 0xC02aaA39b223FE8D0A0e5C4F27eAD9083C756Cc2 'deposit()' --value 0.072ether --rpc-url $ETH_RPC_URL --account root
INIT_POOL=true SEED_USDC=100000000 \
  forge script script/DeployHook.s.sol --rpc-url $ETH_RPC_URL --account root --sender $ROOT --broadcast --slow
```

The wrap is 100 USDC worth of ETH plus about 1% (0.072 at $1,400 per ETH);
work it out at the day's price. Root needs about 102 USDC (100 seed, 2 fund),
plus about 1.8M gas for the hook deploy and seed, about 0.9M per swap and 52k
for each quarantine write. Run `swap` soon after `DeployHook`: the pool price
is fixed when it is created, and an ETH move of a few percent trips the loss
check. The seed is a full-range position owned by root; withdraw it later
through the v4 PositionManager.
