# Parole

**Spending and trading limits for AI agents, written into ENS names and checked before every payment and every swap.**

Parole is our continuity entry for ETHGlobal Agentic Markets. Each AI agent
gets an ENS name, and the name holds its limits: how much it may spend, how
much it may trade, and on what. When an agent is about to read untrusted text
(logs, news, a web page), a watcher puts its name in quarantine and its limits
shrink until a clean decision is made or its parole date comes. Payments go
over x402 on Hedera. Trades go to Uniswap from an on-chain account that
checks every swap against the limits.

- Hosted dashboard: <https://leash-infra.vercel.app/>. No live tree or backend
  is behind it yet. The dashboard in this repo opens with labelled sample data
  until a live tree is configured.
- [September 2026 demo video](https://youtu.be/xX7pC6oQz9Y) (before this event,
  when the project was called Leash)
- What changed during this event, in detail: [CONTINUITY.md](CONTINUITY.md)

## For Hedera and Uniswap judges

| | Hedera | Uniswap |
|---|---|---|
| Before this event (September 2026, last commit [`c7e14ca`](https://github.com/Manvith-Shetty/Parole/commit/c7e14ca)) | x402 payments in HTS USDC settled by Blocky402, an HCS audit topic, plain scheduled transactions for an HBAR drip, one shared wallet for all agents | nothing; all Uniswap work is new |
| New in this event | [parole dates](#parole-dates-a-scheduled-release-on-hedera) (HIP-423 long-term schedules, `ScheduleDelete`), [one account per agent](#agent-accounts-one-hedera-account-per-agent) with an HTS USDC allowance, quarantine and release messages on HCS ([all services](#hedera-services-new-since-september-and-reused)) | [Trading API client and `ParoleAccount`](#trading-on-uniswap), [ParoleHook](#parolehook-a-uniswap-v4-hook) (v4), [developer feedback](FEEDBACK.md) |
| Code with line links | tables at the end of [Agent accounts](#agent-accounts-one-hedera-account-per-agent) and [Parole dates](#parole-dates-a-scheduled-release-on-hedera) | [Uniswap integration: where to look](#uniswap-integration-where-to-look) |
| How far it is tested | unit tests only; nothing from this event has run on a live Hedera network | unit tests, fork tests on Sepolia and mainnet forks, and [live Trading API answers run on a local mainnet fork](#checked-against-the-live-trading-api) |
| Full diff | [`c7e14ca...main`](https://github.com/Manvith-Shetty/Parole/compare/c7e14ca...main) | same |

## What's new for Agentic Markets

Parole was first built in September 2026. During this event we added:

- **Quarantine.** A `quarantined` record on an agent's name shrinks what it and
  every agent under it may spend and trade. It is checked in the payment
  gateway and on chain in `ParoleLedger`.
- **A watcher key that can write only `quarantined`**, using ENSv2 per-key
  roles. It can freeze an agent but can never raise a limit.
- **Taint that follows the data.** In Autopilot and in the trading agent,
  reading logs or news quarantines the agent first, and a plan written from
  that text can't buy repairs or big trades.
- **Trading on Uniswap from `ParoleAccount`.** The agent's key can only call
  `swap`, each swap is checked on its balance changes, and `ParoleLedger`
  charges every parent's swap budget.
- **A port to the production ENSv2 contracts**, with one deploy script for
  Sepolia and Ethereum mainnet. The script also writes an ENSIP-26
  `agent-context` record on each name that says what the agent is for.
- **Hedera changes:** wallets generated from one seed that activate themselves
  once funded, quarantine messages on HCS, rate limits from consensus
  timestamps, budget holds for payments in flight, and the Blocky402
  facilitator and the runner's mirror and USDC picked from `HEDERA_NETWORK`.
- **Parole dates on Hedera.** A quarantine can book a Hedera long-term
  scheduled transaction (HIP-423) that posts a release message to the HCS
  topic after a set time. The runner reads it from the mirror node and clears
  the quarantine if nothing still holds the agent. It is unit-tested only and
  has not run on a live Hedera network yet. See
  [Parole dates](#parole-dates-a-scheduled-release-on-hedera).
- **One Hedera account per agent.** The runner's wallet becomes a treasury
  that opens an account for each agent and gives it an HTS USDC allowance
  equal to its ENS `budget`. A quarantine shrinks the allowance to the
  quarantine cap on the Hedera ledger, and a clear restores it. Each agent
  pulls what it needs and pays from its own account with its own key.
  Unit-tested only; not run on a live Hedera network yet. See
  [Agent accounts](#agent-accounts-one-hedera-account-per-agent).
- **ParoleHook, a Uniswap v4 hook.** Pools that only Parole agents may trade,
  and a mandate check inside `beforeSwap`. Unit-tested and fork-tested on a
  mainnet fork against the real PoolManager and Universal Router 2.1.2; not
  deployed. See [ParoleHook](#parolehook-a-uniswap-v4-hook).
- **Checked against the live Trading API.** Real Trading API responses (live
  API, real key) executed through `ParoleAccount` on a local mainnet fork: an
  allowed buy, a refusal under quarantine, a small buy still allowed, and a
  Chainlink-priced sell. See
  [Checked against the live Trading API](#checked-against-the-live-trading-api).
- **No private keys in env**, payment requests authorized by each agent's own
  signer key, and a dashboard with a Wallets page and a Testnet / Mainnet
  switch.

Status today: nothing from this event is deployed on a live network yet. The
new work runs locally and on forks of Sepolia and Ethereum mainnet. The Hedera
testnet accounts and topic below are from the September build.

## The idea

Picture an app that breaks at 3am. Instead of paging someone, a small team of
AI agents notices, works out what went wrong, and pays for the fix. They can
also rent servers when a job needs one and buy AI answers when they need to
think something through.

The catch with letting agents spend money is that nothing stops them from
spending all of it. That's the part Parole handles. Each agent gets its own
name, and that name carries its rules: how much it can spend, how much per
request, what kinds of services it can buy, and when its permission runs out.

Agents can create helper agents, but a helper can never get more money or more
time than the agent that made it. Before any payment goes through, Parole checks
the rules of the paying agent *and* of every agent above it. If any one of them
says no, no money moves.

![Parole dashboard, Overview page](docs/screenshots/overview.png)

![Parole dashboard, Agents page](docs/screenshots/agents.png)

Both screenshots show the dashboard with sample data.

### What the agents do in this repo

- **Keep an app healthy.** With [Autopilot](#autopilot-three-agents-keep-a-stack-alive),
  one agent watches a small web app, a second works out what broke, and a third
  pays for the repair. Each one has its own limits: the agent that diagnoses
  the problem can't buy repairs, and the one that buys repairs doesn't do the
  diagnosis. If a fix is refused or doesn't work, Autopilot stops and waits for
  a person instead of paying again.
- **Rent servers.** An agent can [rent a container by the minute](#compute-agents-renting-real-infrastructure)
  from a plain-English request like "Run a Redis cache for 10 minutes".
  Revoke the agent, and its servers are shut down within seconds.
- **Buy AI answers.** Agents [pay per token](#hedera-x402-gated-inference-that-agents-pay-for) and pick
  the cheapest provider they're allowed to use. No API keys or sign-ups.
- **Trade on Uniswap.** A [trading agent](#trading-on-uniswap) swaps from its own
  contract account, and every swap is checked against its mandate on chain.
- **Stop trusting what they read.** The moment an agent reads untrusted text
  (logs, news, a web page), [Quarantine](#quarantine) shrinks what it may spend
  and trade until a clean decision is made or its parole date comes.

Every one of those payments goes through the same checks and ends up on a
public record.

Ethereum holds the names and their rules (Sepolia, or mainnet with
[MAINNET.md](MAINNET.md)). **Hedera** handles the payments and the public record
of every one of them.

## Deployments

No tree from this event is deployed on a live network yet. The tree is built
for, and fork-tested against, the **production ENSv2 contracts** on Sepolia and
Ethereum mainnet. Deploy it on either network with
[`contracts/script/DeployQuarantine.s.sol`](contracts/script/DeployQuarantine.s.sol)
(see [contracts/DEPLOY.md](contracts/DEPLOY.md)).

The table lists the existing ENS, Uniswap, token and Chainlink contracts the
tree builds on. None of them are Parole's own contracts.

| Contract | Ethereum mainnet | Sepolia |
|---|---|---|
| ENSv2 registry factory | UserRegistryFactory `0x6B9BCAAd92b05ED24D3e01950048B73E8633053F` | VerifiableFactory `0xDa70306C98E97eCe36F997a21368e53298572991` |
| ENSv2 resolver factory | VerifiableFactory `0x77510ba162dfeA3d8989E3f0928a691B345730D2` | VerifiableFactory `0xDa70306C98E97eCe36F997a21368e53298572991` |
| ENSv2 UserRegistry implementation | `0x3269b830b61b3186Dc6d2f57Cab118E2FBC3E2df` | `0x0822d199699f0a9D378617817a1439663234a126` |
| ENSv2 PermissionedResolver implementation | `0x565b0F456a04Ac9b48758190e90030623Cff57C5` | `0x115eb53F0c60696633855F90b138178Fb40b2b2C` |
| Uniswap Trading API approval proxy | `0x02E5be68D46DAc0B524905bfF209cf47EE6dB2a9` | `0x02E5be68D46DAc0B524905bfF209cf47EE6dB2a9` |
| Uniswap Universal Router 2.1.2 | `0x23617e59A5925b2A4Bf75d73ff6711cD0b29De85` | `0x7E4f6c5e954Da5c61B3423D81E2277431Ac043f3` |
| Older Universal Router, also allowlisted | (same as above) | `0x3A9D48AB9751398BbFa63ad67599Bb04e4BdF98b` |
| Permit2 | `0x000000000022D473030F116dDEE9F6B43aC78BA3` | `0x000000000022D473030F116dDEE9F6B43aC78BA3` |
| Uniswap v4 PoolManager (for `ParoleHook`) | `0x000000000004444c5dc75cB358380D2e3dE08A90` | `0xE03A1074c86CFeDd5C142C4F04F1a1536e203543` |
| Uniswap v4 PositionManager (seeds the hooked pool) | `0xbD216513d74C8cf14cf4747E6AaA6420FF64ee9e` | `0x429ba70129df741B2Ca2a85BC3A2a3328e5c09b4` |
| USDC | `0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48` | `0x1c7D4B196Cb0C7B01d743Fbc6116a902379C7238` |
| WETH | `0xC02aaA39b223FE8D0A0e5C4F27eAD9083C756Cc2` | `0xfFf9976782d46CC05630D1f6eBAb18b2324d6B14` |
| Chainlink ETH/USD (for sells) | `0x5f4eC3Df9cbd43714FE2740f5E3616155c5b8419` | left unset |

On Sepolia the price feed is left unset on purpose. Chainlink has ETH/USD
there (`0x694AA1769357215DE4FAC081bf1f309aDC325306`), but Sepolia's USDC/WETH
pool trades about 97% away from it, so every swap would fail the loss check.
Buys are charged by their USDC outflow, and sells are refused.

All of these come from `_net` in
[`contracts/script/ParoleTree.sol`](contracts/script/ParoleTree.sol#L97-L124),
except the two v4 rows, which are in
[`contracts/src/ParoleV4.sol`](https://github.com/Manvith-Shetty/Parole/blob/main/contracts/src/ParoleV4.sol#L51-L52) and
[`contracts/script/HookLiquidity.sol`](https://github.com/Manvith-Shetty/Parole/blob/main/contracts/script/HookLiquidity.sol#L20-L21).

The September tree (registry `0x51d32Dfa5bAf7e3E1D718fdD37D0c346c5Ba7838` on Sepolia) was built on the ENSv2
beta implementation. Its agent names have expired (`sub.agent.root` on
2026-10-11, `agent.root` on 2026-11-10), so it stays on chain only as the
record of the September build. Its broadcast file,
[`contracts/broadcast/DeployMandate.s.sol/11155111/`](contracts/broadcast/DeployMandate.s.sol/11155111/),
is kept as evidence of that deploy.

## ENSv2 features used

| Feature | Where |
|---|---|
| Own subname registries, own rules | three UserRegistry proxies plus `MandateRegistrar`, which mints a child only inside its parent's budget and expiry, and only for the owner or a named minter |
| Per-key access control | the watcher holds a setter role for the `quarantined` key only (`grantSetterRoles`). Its write to `budget` or `swapBudget` reverts |
| Subnames own their data | one PermissionedResolver per name, records seeded in its `initialize` call |
| Reading through `resolve` | gateway, ledger and dashboard all read text records via `resolve(dnsName, text(...))` |
| Expiring, revocable | per-name expiries. One `unregister` of `root` takes the whole tree dark, for payments and swaps alike |
| AI agents as namespaces | each agent (diagnoser, repairer, trader) acts under its own name |
| Agent text records ([ENSIP-26](https://docs.ens.domains/ensip/26), a draft) | the deploy script writes an `agent-context` record on each name: plain text that says what the name is, which ParoleAccount it goes with (none for `root`), and which limits apply. The fork test `testAgentContextRecordsResolve` reads it back on both networks, and the dashboard shows it on an agent's Permissions tab. No `agent-endpoint[...]` record is written, because Parole has no public endpoint yet |

Known gap: the tree is standalone, not mounted under the ENS root, so the
Universal Resolver can't reach it. Parole walks its own registries.

## How it works

![How Parole works](docs/architecture.png)

The picture's source is
[`docs/architecture.excalidraw`](docs/architecture.excalidraw).

The new path, from untrusted text to a smaller trade:

```mermaid
flowchart LR
  U[Untrusted text<br/>logs, news] --> R[agent-runner<br/>crates/agent]
  R -- "before reading" --> W[watcher key]
  W -- "setText(quarantined)" --> E[("Agent's ENS name<br/>PermissionedResolver")]
  R -- "x402 payment" --> G[gateway<br/>MandateGuard]
  G -- "reads quarantined" --> E
  G -- "refuses or shrinks" --> R
  R -- "swap" --> A[ParoleAccount]
  A -- "charge" --> L[ParoleLedger]
  L -- "reads quarantined" --> E
  L -- "refuses or caps" --> A
  A -- "if allowed" --> P[Uniswap API proxy<br/>Universal Router 2.1.2]
  R -- "parole.quarantine.v1" --> T[(HCS topic<br/>Hedera)]
  R -- "book parole date" --> S[Hedera schedule<br/>HIP-423]
  S -- "parole.release.v1" --> T
```

- **`contracts/src/MandateRegistrar.sol`**: `registerChild` enforces `child.budget ≤
  parent.budget` (read live through the parent's resolver) and `child.expiry ≤
  parent.expiry`, checks the target registry really is the parent's subregistry,
  and mints with a bitmap that omits transfer roles.
- **`contracts/src/ParoleLedger.sol`**: walks the tree on chain for a swap and
  charges `swapBudget` at every ancestor; refuses on quarantine, unknown assets,
  per-call and total limits, and expiry, naming the blocking ancestor.
- **`contracts/src/ParoleAccount.sol`**: the trading agent's account. The agent's
  key can only call `swap`. Each swap is checked on its balance changes, not on
  the calldata, so any Uniswap route works, and nothing but the input token may
  leave. Sells are valued with Chainlink and capped by `maxLossBps`.
- **`contracts/src/ParoleHook.sol`**: an optional Uniswap v4 hook for
  agents-only pools that runs the same `ParoleLedger` check inside
  `beforeSwap` ([ParoleHook](#parolehook-a-uniswap-v4-hook)).
- **`contracts/src/EnsText.sol`**: reads text records the production way.
- **`contracts/script/ParoleTree.sol`**: the shared builder behind the deploy
  script and the fork tests, with per-chain addresses and limits.
- **`crates/mandate`**: `MandateGuard` walks the ancestor chain fresh on every
  payment; `EnsResolver` follows real `getSubregistry` pointers;
  `EnsQuarantiner` writes the `quarantined` record with the watcher key.
- **`crates/gateway`**: x402-gated services; `MANDATE_MODE=ens`, `mock` (seeded
  in-memory tree, refused on mainnet) or `off`. HCS receipts and refusals.
- **`crates/agent`**: the CLI buyer and the runner (paid runs, Autopilot, the
  trading agent, quarantine).

## Run it

```sh
cargo test --workspace
```

Last run: 140 test functions, 134 passed, 0 failed, 6 ignored. The ignored
ones need the network, Docker or a live chain. By crate: mandate 29 (plus 3
ignored live tests), gateway 24 + 1 (2 ignored, they need Docker), agent
runner 48, agent library 11, common 18 (1 ignored), meter 3.

Plain `forge test` runs the contract unit tests: 62 passed (10 registrar, 31
ParoleAccount, 21 ParoleHook), with the 25 fork tests (10 `ParoleTreeFork`, 15
`ParoleHookFork`) reported as skipped. The fork tests need a fork URL, so run
them on their own. Last runs:

| Suite | Mainnet fork | Sepolia fork |
|---|---|---|
| `ParoleTreeFork` | 10 of 10 | 9 passed, 1 skipped (the mainnet-only Chainlink sell test) |
| `ParoleHookFork` | 15 of 15 | not run (the suite skips unless the chain id is 1) |

```sh
cd contracts
forge test
forge test --match-contract ParoleTreeFork --fork-url https://ethereum-rpc.publicnode.com
forge test --match-contract ParoleTreeFork --fork-url https://ethereum-sepolia-rpc.publicnode.com
forge test --match-contract ParoleHookFork --fork-url https://ethereum-rpc.publicnode.com
```

`scripts/fork-e2e.sh` runs live Trading API answers through `ParoleAccount` on
a local mainnet fork (see
[Checked against the live Trading API](#checked-against-the-live-trading-api)).
It needs `UNISWAP_API_KEY` in `crates/agent/.env`.

Against a deployed tree:

```sh
PAROLE_RPC_URL=$ETH_RPC_URL PAROLE_TOP_REGISTRY=0x... PAROLE_LEAF=sub.agent.root \
  cargo test -p mandate --test live_sepolia -- --ignored --nocapture

MANDATE_MODE=ens ETH_RPC_URL=... MANDATE_REGISTRY_ADDRESS=0x... cargo run -p gateway
```

Environment templates: `crates/*/.env.example` (testnet) and
`crates/*/.env.mainnet.example`.

## Hedera: x402-gated inference that agents pay for

A real service on Hedera, sold per token over x402 and settled by the
**Blocky402** facilitator in **USDC** (HTS `0.0.429274` on testnet,
`0.0.456858` on mainnet). There are no API keys,
no accounts and no subscriptions: an agent discovers providers, prices its
prompt with each one, pays the cheapest, and gets served. Before a price is
ever named, the gateway checks the agent's ENS mandate and every parent above it.

| What | Value |
|---|---|
| Network | Hedera testnet (`hedera:testnet`) or mainnet (`HEDERA_NETWORK=mainnet`), x402 v2 `exact` scheme |
| Facilitator | `https://api.testnet.blocky402.com` (mainnet: `https://api.blocky402.com`), which also pays the Hedera network fee |
| Settlement asset | USDC, HTS token [`0.0.429274`](https://hashscan.io/testnet/token/0.0.429274), 6 decimals |
| Provider payee (September 2026) | [`0.0.10492140`](https://hashscan.io/testnet/account/0.0.10492140) |
| Shared agent wallet, payer (September 2026) | [`0.0.10499031`](https://hashscan.io/testnet/account/0.0.10499031) |
| Audit trail, HCS topic (September 2026) | [`0.0.10494264`](https://hashscan.io/testnet/topic/0.0.10494264): receipts and refusals from the September build |

The three testnet IDs are the September 2026 deployment. Their last activity
was on 2026-09-18. In September every agent paid from that one shared wallet.
The new build makes its Hedera wallets from the key file (see below): the
runner's wallet is now a treasury, and with `PAROLE_AGENT_ACCOUNTS=on` (the
default) each agent pays from its own account
([Agent accounts](#agent-accounts-one-hedera-account-per-agent)).
`PAROLE_AGENT_ACCOUNTS=off` keeps the September behaviour: every agent pays
from the runner's one wallet. Quarantine messages (`parole.quarantine.v1`),
release messages (`parole.release.v1`) and allowance messages
(`parole.allowance.v1`) have not been published to a live topic yet.

### Hedera services: new since September, and reused

| Service | September | This event |
|---|---|---|
| HCS topic (consensus service) | discovery, receipts, refusals | reused; new message kinds `parole.quarantine.v1`, `parole.release.v1`, `parole.allowance.v1` |
| HTS USDC and x402 settled by Blocky402 | yes | reused; with agent accounts the payer is the agent's own account |
| Mirror node | balances and topic replay | reused; also reads allowances, approved transfers and schedules |
| Scheduled transactions | plain schedules for the HBAR allowance drip | reused for the drip |
| Long-term scheduled transactions (HIP-423) with `ScheduleDelete` | no | **new**: parole dates |
| `CryptoApproveAllowance` (HTS token allowance) | no | **new**: one USDC allowance per agent |
| Approved token transfers (`is_approval`) | no | **new**: the agent pulls from the treasury |
| Account auto-creation from an ECDSA key alias, one per agent | no | **new**: the treasury opens each agent's account |

None of the new rows has run on a live Hedera network yet.

### Architecture

```mermaid
flowchart LR
  UI[Dashboard<br/>frontend/] -- "POST /v1/run (SSE)" --> R[agent-runner<br/>crates/agent]
  T -- "announcements (discovery)" --> R
  R -- "quote + /v1/authorize" --> A[provider A :4021<br/>inference]
  R -- "quote + /v1/authorize" --> B[providers B, C :4022-4023<br/>inference]
  R -- "quote + /v1/authorize" --> D[provider D :4024<br/>compute]
  A & B & D -- "policy engine" --> ENS[(ENSv2 tree<br/>Ethereum)]
  A & B & D -- "verify + settle" --> F[Blocky402]
  F -- "USDC transfer" --> H[(Hedera testnet)]
  A & B & D -- "announce / receipt / refusal" --> T[(HCS topic)]
  UI -- "mirror node" --> T
  UI -- "RPC" --> ENS
```

- **`crates/gateway`**: the paid service. `GET /.well-known/x402` is the
  manifest (discovery), `POST /v1/quote` prices a prompt, and `POST /v1/infer`
  is gated by the mandate guard and then the x402 layer. It publishes receipts
  and refusals to HCS. The model behind the paywall is whatever you connect in
  the dashboard (Settings → AI provider): Claude, OpenAI, Hugging Face's
  Inference Providers router, or any OpenAI-compatible server. Keys are checked,
  saved on the server next to its key file, and swapped in without a restart;
  `HF_TOKEN` or `OPENAI_BASE_URL` in env still work as a fallback (the demo
  providers serve Qwen3 4B and Qwen3 235B), and a deterministic stub answers
  when nothing is connected. Payment settles only after
  the model answers: if it fails, the gateway returns 502 and nothing is
  charged.
- **`crates/agent`**: the buyer. `agent` is the CLI; `agent-runner` is the same
  flow behind HTTP, streaming each step to the dashboard as server-sent events.
  Both make their Hedera wallets from the seed in their key file
  (`PAROLE_KEY_FILE`, `.parole/keys.json` by default): the runner makes the
  treasury and one account key per agent, and the CLI pays from the treasury
  wallet. No key goes in env, and the browser never sees it.
- **`crates/meter`**: per-token pricing. A quote is
  `input × per_1k_input + max_output × per_1k_output` (with a minimum), so two
  prompts cost two different amounts. The response reports tokens used and the
  output credit that was paid for but not consumed.
- **`frontend`**: the dashboard. **Run a paid request** drives the runner and
  shows every step live, then finds the run's own message on HCS.

### Payment flow

```mermaid
sequenceDiagram
  participant Ag as Agent (runner)
  participant G as Gateway
  participant M as ENS mandate
  participant F as Blocky402
  participant H as Hedera
  participant T as HCS topic
  Ag->>G: GET /.well-known/x402, POST /v1/quote
  G-->>Ag: quote (amount in USDC, per token)
  Ag->>G: POST /v1/infer?quote=…&agent=sub.agent.root
  Ag->>G: POST /v1/authorize (dry run: every check, every node)
  G-->>Ag: APPROVED or DENIED + checklist
  G->>M: walk sub.agent.root → agent.root → root again, on the real request
  alt any check fails on any node
    G-->>Ag: 403 names the blocking ancestor
    G->>T: refusal
  else mandate allows it
    G-->>Ag: 402 Payment Required (exact, USDC, payTo, feePayer)
    Ag->>G: retry with a signed TransferTransaction
    G->>F: verify + settle
    F->>H: submit transfer
    G-->>Ag: 200 completion + payment-response (tx id)
    G->>T: receipt (tx id, usage, mandate path)
  end
```

### Run the paid demo locally

No private key goes in any `.env` file. The gateway and the runner each create
a key file on first start (`PAROLE_KEY_FILE`, `.parole/keys.json` by default)
and make the wallets they need from its seed (Hedera wallets, and on the
runner also the watcher, the trader and one signer per agent). They refuse to start if a raw key such as
`HEDERA_PRIVATE_KEY`, `HEDERA_OPERATOR_KEY` or `WATCHER_KEY` is set.

1. Provider A, the main gateway. Copy `crates/gateway/.env.example` to
   `crates/gateway/.env` and set `PAYMENT_ACCOUNT_ID` (the payee, which must be
   associated with the USDC token). Leave `HCS_TOPIC_ID` empty for now (clear the
   template's placeholder): the gateway starts without HCS receipts, and you
   create the topic in step 5.
   The template uses `MANDATE_MODE=ens`, which needs `ETH_RPC_URL` and the
   `MANDATE_REGISTRY_ADDRESS` of a deployed tree. No tree from this event is
   deployed yet, so either deploy one to Sepolia first
   ([contracts/DEPLOY.md](contracts/DEPLOY.md)) or set `MANDATE_MODE=mock` for
   a seeded in-memory tree.

   ```sh
   cd crates/gateway && cargo run -p gateway
   ```

2. Providers B, C (inference), parole-compute (containers) and parole-ops
   (repairs on `demo/shop`, which it brings up). They are the same binary with
   other names, categories and prices, and each announces itself on HCS.

   ```sh
   scripts/demo-providers.sh
   ```

3. The agent runner. Copy `crates/agent/.env.example` to `crates/agent/.env`
   and leave `HCS_TOPIC_ID` empty there too until step 5.

   ```sh
   cd crates/agent && PROVIDERS=http://localhost:4021,http://localhost:4022,http://localhost:4023 \
     cargo run -p agent --bin agent-runner
   ```

4. The dashboard.

   ```sh
   cd frontend && npm install && npm run dev
   ```

5. Fund the wallets from the dashboard's Wallets page. Send a few HBAR to each
   Hedera wallet shown (the runner's treasury and the gateway). Hedera creates
   the account when the HBAR arrives, and Parole then opens it to USDC by
   itself. After that, send testnet USDC to the treasury. The runner then opens
   and funds each agent's account itself (`PAROLE_AGENT_HBAR` each) and sets
   its allowance; you never fund agent accounts by hand. The HCS topic can be
   created from the same page; put its ID in `HCS_TOPIC_ID` on both services
   and restart them.

6. Overview → "Run a paid request".

Or run one purchase from the terminal: `cd crates/agent && cargo run -p agent --bin agent`.
It uses the same key file and pays from the treasury wallet; the CLI does not
use agent accounts.

### The policy engine

Parole decides; the agent only asks. Before any price is named, the gateway's
policy engine (`crates/mandate`, `MandateGuard`) walks the agent's ENS chain
root to leaf and runs these checks against every node:

| Check | Rule |
|---|---|
| Agent active | the name resolves in the tree |
| Request signed by the agent | when the name has a `signer` record (always on mainnet), the request carries that key's signature over `parole:{quote}:{agent}` |
| Not expired or revoked | the node's ENS expiry is in the future |
| Not quarantined | if `quarantined` is set, only `quarantineAllows` services pass, up to `quarantineMaxPerCall` |
| Service permitted | the provider's category is in `allowedServices` |
| Asset permitted | the payment asset is in `allowedAssets` (or is the budget asset) |
| Within authority | `budget` ≥ the subtree's spend so far, payments in flight, and this payment. Spend is replayed from HCS, so it counts across providers and restarts |
| Within per-request limit | amount ≤ `maxPerCall` |
| Within rate | spend in the last 60 seconds plus this payment ≤ `ratePerMinute` |

`POST /v1/authorize` runs the same evaluation without paying; `GET /v1/spent`
shows what each name has spent. A refusal on `/v1/infer` returns the full
checklist in its `403` and is published to HCS. If the chain can't be read,
the answer is "unavailable", not "revoked", and nothing is paid. Payments that
are approved but not yet settled are held against the budget, so two at once
can't both slip through.

### Discovery

Every gateway announces itself on the HCS topic when it starts
(`parole.service.announce.v1`: provider, category, model, base URL, pricing).
The agent runner discovers providers by replaying the topic (plus any in
`PROVIDERS`), fetches each live manifest, keeps the ones selling the requested
category, quotes them, and asks each one's policy engine, cheapest first, until
one approves. `scripts/demo-providers.sh` starts three extra providers: B and C
sell inference at other prices, D sells compute, which no agent's policy allows.

### Agent accounts: one Hedera account per agent

In September all agents paid from one shared wallet, and only the gateway's
checks limited what each agent could spend. Now the runner's wallet is a
**treasury**, and each agent gets its own Hedera account whose USDC allowance
is set on the Hedera ledger, so Hedera itself caps what each agent can pull.
The treasury key and the agent keys are still in the runner's one key file, so
this does not protect against a leaked runner.

1. **Key.** Each agent's account key comes from the runner's key file, under
   the label `hedera-agent:<name>`.
2. **Account.** The treasury sends `PAROLE_AGENT_HBAR` (2 by default) to the
   agent key's ECDSA alias, and Hedera creates the account. USDC arrives through
   auto-association when the account has a free slot; otherwise the agent
   associates it itself.
3. **Allowance.** The treasury approves a USDC allowance for the agent
   (`CryptoApproveAllowance`). It equals the agent's ENS `budget` minus what it
   has already pulled.
4. **Quarantine.** When the agent's `quarantined` record is set, the allowance
   shrinks to its `quarantineMaxPerCall` (minus what it pulled since the
   quarantine began). A clear restores the budget left. The runner also checks
   every 2 minutes, so a quarantine written by someone else is picked up too.
5. **Paying.** Before a payment the agent pulls just the amount it is short
   from the treasury with an approved transfer that it signs and pays for. The
   runner re-checks the allowance first, then waits (up to 15 s) until the
   mirror node shows the new balance. The x402 payment is then signed by the
   agent's own key and paid from its own account.
6. **Audit.** Each allowance change is published on HCS as
   `parole.allowance.v1` (agent, account, treasury, token, allowance, reason,
   transaction).

`PAROLE_AGENT_ACCOUNTS=on` is the default. With `off`, every agent pays from
the treasury, as in September. The runner opens accounts only for the names it
drives (`AGENT_NAMES` and the Autopilot and trader agents), refuses any other
name, and never falls back to the treasury when an agent's account is not
ready. Only the treasury needs HBAR and USDC; it funds the rest. `GET
/v1/wallets` lists every agent account with its balance, allowance and status,
and the dashboard shows them on the Wallets page and the agent page.

Limits:

- The allowance is a total, but `quarantineMaxPerCall` is a per-call limit in
  the gateway. A quarantined agent that the gateway would let make several
  small calls can pull the cap only once.
- Only the agent's own record counts. A quarantine or budget on an ancestor
  does not shrink a descendant's allowance; the gateway still enforces it.
- USDC already in an agent's account is not clawed back. The allowance check
  runs only when a pull is needed, so an agent with leftover USDC pays without
  it; the gateway's check still applies.
- Without an ENS reader on the runner (`QUARANTINE_MODE=mock`, or `ETH_RPC_URL`
  / `MANDATE_REGISTRY_ADDRESS` unset) the budget comes from the gateway and
  there is no quarantine cap, so a quarantined agent cannot pull at all.

Status: unit-tested only (16 tests in `accounts.rs`, three of which decode
the built Hedera transactions, plus new tests in `mirror.rs`,
`hedera_wallet.rs` and `keys.rs`). Nothing has run on Hedera. Still to
check live: that Blocky402 accepts a key-alias account as the payer, that the
approved transfer works with the agent as payer, that approving 0 is
accepted, and how far the mirror node lags.

| What | Code |
|---|---|
| Per-agent key label | [`keys.rs` L107-L109](https://github.com/Manvith-Shetty/Parole/blob/main/crates/mandate/src/keys.rs#L107-L109) |
| `PAROLE_AGENT_ACCOUNTS` and `PAROLE_AGENT_HBAR` parsing | [`accounts.rs` L48-L74](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/bin/agent_runner/accounts.rs#L48-L74) |
| Allowance target: budget left, or the quarantine cap minus pulls since the quarantine | [`accounts.rs` L94-L124](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/bin/agent_runner/accounts.rs#L94-L124) |
| The `parole.allowance.v1` message | [`accounts.rs` L144-L156](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/bin/agent_runner/accounts.rs#L144-L156) |
| The three transactions: fund the alias, approve the allowance, approved pull | [`accounts.rs` L163-L180](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/bin/agent_runner/accounts.rs#L163-L180) |
| Which agents get accounts, and the budget source | [`accounts.rs` L271-L318](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/bin/agent_runner/accounts.rs#L271-L318) |
| Top-up before a payment: re-check the allowance, pull, wait for the mirror node | [`accounts.rs` L400-L487](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/bin/agent_runner/accounts.rs#L400-L487) |
| Reconcile: read budget and quarantine, open the account, read the allowance and past pulls, approve | [`accounts.rs` L519-L570](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/bin/agent_runner/accounts.rs#L519-L570) |
| Opening and funding the account, setting the allowance | [`accounts.rs` L572-L672](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/bin/agent_runner/accounts.rs#L572-L672) |
| Budget and quarantine read (ENS, or the gateway in mock mode) | [`accounts.rs` L674-L706](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/bin/agent_runner/accounts.rs#L674-L706) |
| After a quarantine write: shrink or restore at once | [`accounts.rs` L722-L738](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/bin/agent_runner/accounts.rs#L722-L738), called from [`parole.rs` L440](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/bin/agent_runner/parole.rs#L440) |
| HCS announcer and the 2-minute sweep | [`accounts.rs` L740-L779](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/bin/agent_runner/accounts.rs#L740-L779) |
| Association (auto-association slot, or the agent associates itself) | [`hedera_wallet.rs` L163-L200](https://github.com/Manvith-Shetty/Parole/blob/main/crates/common/src/hedera_wallet.rs#L163-L200) |
| The payment uses the agent's own account and key | [`main.rs` L676-L678](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/bin/agent_runner/main.rs#L676-L678) |
| Pay lock, top-up, then the x402 payment | [`main.rs` L817-L840](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/bin/agent_runner/main.rs#L817-L840) |

![Wallets page: the treasury and each agent's own Hedera account and allowance](docs/screenshots/wallets.png)

The Wallets page with sample data. Two agents are quarantined, so their
allowance is down to 5 USDC instead of their budget.

### Parole dates: a scheduled release on Hedera

When the runner quarantines an agent, it also books a parole date: a Hedera
scheduled transaction that posts a release message to the HCS topic once
`PAROLE_RELEASE_SECS` seconds have passed. Hedera only posts the message. The
runner reads it from the mirror node, checks the agent, and writes the ENS
clear itself.

September already used plain scheduled transactions for the HBAR allowance
drip (`crates/gateway/src/bin/allowance_drip.rs`): a loop in the program set
the timing, and each schedule ran as soon as it was signed. What is new:

- **Long-term scheduled transactions (HIP-423).** The schedule has
  `expiration_time` set to the parole date and `wait_for_expiry(true)`, so it
  runs at that time and not before. What it runs is an HCS topic message, not
  a transfer. The runner's account pays, and the runner's key is the admin key.
- **Schedule deletion.** If the runner quarantines the agent again or clears
  it early, it deletes the old schedule with `ScheduleDeleteTransaction` (up
  to 3 tries). The runner keeps pending schedule ids in memory only, so after
  a restart an old schedule is not deleted; its release still posts and is
  ignored. A clear made from the dashboard does not go through the runner, so
  it leaves the schedule in place too.
- **Release driven by the mirror node.** The runner polls the topic on the
  mirror node every 10 seconds and only looks at messages paid for by its own
  Hedera account. Before acting on a release it also checks, on the mirror
  node, that the message was posted by a scheduled transaction, that the
  schedule is one it booked for that `release_id` and was created by its own
  account, and that the message came at the parole date (5 s of clock skew
  allowed). So a release message posted straight to the topic, even with
  the runner's Hedera key, does not clear anything. The mirror-node fields it
  reads (`scheduled` on the transaction, `creator_account_id` and
  `executed_timestamp` on the schedule) were checked on the testnet mirror
  against an existing schedule from someone else, not one of ours.

Two message kinds:

- `parole.quarantine.v1` (from before) gets three optional fields when a date
  is booked: `release_at` (the time), `release_schedule` (the schedule id) and
  `release_id` (an id for this date). The clear written at the parole
  date carries `release_schedule` when the runner knows it.
- `parole.release.v1` (new) is what the schedule posts: `agent`, `reason`,
  `release_id`, `scheduled_at` and `release_at`. It can't carry its own
  schedule id, because that id only exists once the schedule is created, so
  the runner matches it by `release_id`.

When a release arrives, the runner reads the agent's `quarantined` record and:

- ignores it unless its `release_id` is the newest parole date the runner
  knows for the agent (a quarantine whose booking failed counts as "no date"),
  and ignores it if the agent is already cleared or the record now holds
  another reason
- books a new date if something still holds the agent: the current Autopilot
  incident, or a trading pass that is reading untrusted news (the record is
  not written again)
- otherwise clears the record and publishes the clear on HCS, like any other
  clear

The runner reads new topic messages to the end before it judges any release in
them, so after a restart an old release is checked against the newest
quarantine, not the one before it. On start it reads back one day plus
`PAROLE_RELEASE_SECS`. A release it can't handle yet (mirror node or ENS RPC
trouble) is kept and retried, from 30 s up to every 10 min; until then the
agent stays quarantined.

Quarantine writes for one agent wait for each other, but not for Hedera: the
schedule is booked after the ENS write, and the HCS message for that write is
sent once the booking is done or has failed. If the agent's record changed
while the booking ran, the new schedule is deleted and not announced.

`PAROLE_RELEASE_SECS` (in `crates/agent/.env`) is the time from quarantine to
parole date in seconds: 900 by default, also 900 if the value doesn't parse,
and `0` turns parole dates off. A date is booked only with `QUARANTINE_MODE`
set to `ens` or `mock`, `HCS_TOPIC_ID` set, and the runner's Hedera wallet
funded. If booking fails or takes more than 20 seconds, the quarantine stands
without a date. A trading pass counts as holding its agent from the quarantine
until the clear, for at most 10 minutes. In mock mode the runner reads the
record from its own last write, or from the providers after a restart.

The dashboard shows the parole date on the agent page, in UTC with the time
left (such as "in 12 min", or "passed, release pending") and a HashScan link
to the schedule, and lists release events in the activity feed. It shows the
date only when the latest quarantine message on HCS has the same reason as the
ENS record.
The schedule ids in its sample data are made up.

Status: unit-tested only (17 tests in `parole.rs`). Nothing has run on a live
Hedera network yet. Still to check live: that the mirror node gives the
runner's account as the payer of a message posted by a schedule (if not, no
release is acted on and no parole date fires), that the network accepts
long-term schedules, that the
runner's key meets the topic's submit key for the scheduled message, and that
the delete works with the runner's key as admin key.

| What | Code |
|---|---|
| The schedule: topic message inside, `expiration_time`, `wait_for_expiry`, payer, admin key, memo | [`parole.rs` L354-L373](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/bin/agent_runner/parole.rs#L354-L373) |
| Booking: the release message (under 1024 bytes, one chunk), execute, read the schedule id | [`parole.rs` L375-L400](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/bin/agent_runner/parole.rs#L375-L400) |
| Deleting an old schedule (up to 3 tries) | [`parole.rs` L402-L437](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/bin/agent_runner/parole.rs#L402-L437) |
| After each quarantine write: delete the old date, then per agent and in order book the new one (20 s limit) and send the HCS message; drop a booking if the record changed meanwhile | [`parole.rs` L439-L508](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/bin/agent_runner/parole.rs#L439-L508) |
| The quarantine write: a per-agent lock around the ENS write only | [`taint.rs` L164-L197](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/bin/agent_runner/taint.rs#L164-L197) |
| Per-agent state: write generation, the pending date, and the trading-pass hold | [`parole.rs` L186-L225](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/bin/agent_runner/parole.rs#L186-L225) |
| Release watcher: start-up, 10 s loop, read to the end of the topic before judging, retries | [`parole.rs` L523-L628](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/bin/agent_runner/parole.rs#L523-L628) |
| Decoding topic messages, own payer only | [`parole.rs` L295-L318](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/bin/agent_runner/parole.rs#L295-L318) |
| The decision: ignore, new date, or release (newest date only) | [`parole.rs` L250-L262](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/bin/agent_runner/parole.rs#L250-L262) |
| Checks that the release came from this runner's schedule at the parole date | [`parole.rs` L264-L293](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/bin/agent_runner/parole.rs#L264-L293) |
| Acting on a release: check it, read the record, decide, clear or book a new date | [`parole.rs` L634-L735](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/bin/agent_runner/parole.rs#L634-L735) |
| Whether the current Autopilot incident still holds the agent | [`autopilot.rs` L105-L107](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/bin/agent_runner/autopilot.rs#L105-L107) |
| `PAROLE_RELEASE_SECS` parsing | [`parole.rs` L232-L237](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/bin/agent_runner/parole.rs#L232-L237) |
| Unit tests | [`parole.rs` L737-L1018](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/bin/agent_runner/parole.rs#L737-L1018) |

![An agent's page: its parole date and its Hedera account](docs/screenshots/agent-detail.png)

A quarantined agent's page with sample data: when its parole date fires, the
Hedera schedule behind it, and its allowance while quarantined.

## Compute: agents renting real infrastructure

The same payment and policy path sells containers, not only tokens. A gateway
started with `COMPUTE_BACKEND=docker` becomes a **compute broker**: it rents
containers on the local Docker daemon, prepaid by the minute, and never hands
out credentials. `scripts/demo-providers.sh` starts one as `parole-compute`
(port 4024, $0.0002/min).

1. **Task → job.** The owner gives an agent a task in plain words ("Run a Redis
   cache for 10 minutes"). The runner plans it into a job the broker offers
   (`image`, `command`, `minutes`): with an AI provider connected on the runner
   (Settings page, or `HF_TOKEN` and `PLANNER_MODEL` as a fallback), a model proposes it, constrained to the
   broker's image allowlist and time limit; otherwise keyword rules do. The
   planner only proposes.
2. **Quote → authorize → pay.** Priced per minute, checked by the policy engine
   (`compute` must be in `allowedServices` at every node), paid over x402.
3. **Provision.** The container starts with CPU, memory and process limits and
   a deadline. Docker failing means a 502, and the payment is never settled.
4. **Teardown.** A reaper removes it when the prepaid time ends, and within
   ~20s if the paying agent's authority is revoked or expires, so revoking an
   agent stops its infrastructure. Every teardown is published to HCS.
5. **Extend.** More time is a new payment through the same policy check
   ("Add 5 min" on Services → Running now); only the paying agent can extend.

Endpoints on a compute broker: `POST /v1/quote` with `{ job }`, the same gated
`/v1/infer`, `GET /v1/resources`, and `POST /v1/resources/{id}/stop` (the
owner's kill switch, which needs `ADMIN_TOKEN`). Payment settles before the
container starts, and a container whose agent is quarantined away from
`compute` is torn down like a revoked one.

To let an agent buy compute, add `compute` to its `allowedServices` and every
parent's (only root can write `allowedServices`; the watcher can write only
`quarantined`). The script finds each resolver and
prints a `cast send ... --account root` command for your root wallet to sign;
no key goes in env:

```sh
cd frontend
node scripts/set-record.mjs root allowedServices inference,compute
node scripts/set-record.mjs agent.root allowedServices inference,compute
```

`agent.root` can then rent containers; `sub.agent.root` stays inference-only
and is denied, which is the other half of the demo.

## Autopilot: three agents keep a stack alive

`demo/shop` is a small Docker Compose app: `web` (front end on :8088) proxies
`/api` to `api`, which keeps its counter in `cache` (Redis). Nothing restarts
on its own. A gateway started with `OPS_COMPOSE_FILE` becomes an **ops
provider** (`parole-ops`, port 4025): it brings the stack up, reports its health
for free (`GET /v1/ops/health`: container states, healthchecks, recent logs,
an end-to-end probe) and sells a small menu of repairs over x402 at $0.0005
each: `start`, `restart`, `unpause` or `recreate`, on a service of that stack
and nothing else. No shell, no arguments.

The agent runner's autopilot (Dashboard → **Autopilot**) splits the work
across three agents, each under its own mandate:

| Agent | Default | Does | Pays for |
|---|---|---|---|
| Detect | `watcher` | reads health every 2s; opens an incident after two failed checks | nothing, so it needs no authority |
| Diagnose | `sub.agent.root` | gets the evidence and the repair menu, returns a root cause and the fewest repairs | LLM inference (`inference`) |
| Repair | `agent.root` | buys each repair, stops once the stack is healthy | repairs (`ops`) |

Then the detector confirms recovery from outside and the incident records the
time to fix. The model only proposes; its plan is filtered to the menu, and if
it can't be bought or parsed the built-in runbook decides (and says so).
`sub.agent.root` can't buy `ops`, so the agent that reasons can't act. If a
repair is denied, or it doesn't bring the stack back, autopilot pauses itself
instead of paying again. Every payment is policy-checked and on HCS; repair
receipts carry what was run (`resource: "start cache"`).

Break it from the page (Kill the Redis cache, Stop the API, Freeze the web
server) or from a terminal (`docker compose -p parole-shop kill cache`). To let
`agent.root` repair, add `ops` along its chain:

```sh
cd frontend
node scripts/set-record.mjs root allowedServices inference,compute,ops
node scripts/set-record.mjs agent.root allowedServices inference,compute,ops
```

Runner endpoints: `GET /v1/autopilot` (state, incidents), `POST /v1/autopilot`
`{ enabled }`, `POST /v1/autopilot/respond` (once, now), `POST
/v1/autopilot/chaos` `{ scenario }`. Set `AUTOPILOT=1` to start it on;
`AUTOPILOT_{DETECT,DIAGNOSE,FIX}_AGENT` and `OPS_PROVIDER` override the defaults.
One incident costs about $0.0013: a diagnosis (~$0.0008) and one repair.

## Quarantine

An agent that reads untrusted text can be steered by it. Parole treats that as
a change of authority, not a prompt problem: before an agent reads logs, news
or anything else from outside, a **watcher** key writes `quarantined` on its
ENS name (with where the text came from). From then on, at that name and every
name under it:

- only the services in `quarantineAllows` can be bought, up to
  `quarantineMaxPerCall` (it can still pay to think, but not to act)
- swaps are capped at `quarantineSwapMaxPerCall` by `ParoleLedger` on chain
- with [agent accounts](#agent-accounts-one-hedera-account-per-agent) on, the
  quarantined name's own USDC allowance on Hedera shrinks to
  `quarantineMaxPerCall` (only that name's, not its children's;
  unit-tested; not yet run on a live Hedera network)
- the record is cleared (`0`) after a decision made from trusted data, or at
  the agent's [parole date](#parole-dates-a-scheduled-release-on-hedera) if
  nothing still holds it (built and unit-tested; not yet run on a live Hedera
  network)

The watcher can write `quarantined` and nothing else, so it can freeze an
agent but never raise a limit. If the quarantine write fails, the tainted step
is skipped, never run with full authority. The runner also publishes every
quarantine and every clear to the HCS topic (`parole.quarantine.v1`: agent,
reason, why, and the Ethereum transaction that wrote it), so the Hedera trail
shows when an agent lost authority and when it got it back. The message format
is unit-tested, but no quarantine message has been published to a live topic
yet.

In Autopilot, the logs are untrusted: the diagnoser is quarantined before it
reads them, a plan written from them can't buy repairs, and a clean diagnosis
from structured health alone decides what is bought. The `poison-logs` chaos
scenario writes an injection into the logs and then kills the cache, so you
can watch the injected repair get dropped.

![Activity page: quarantines, allowance changes and a release on Hedera](docs/screenshots/activity.png)

The Activity page with sample data: quarantines with their parole dates, the
allowance changes that follow them, and a release fired on Hedera.

## Trading on Uniswap

Status: this path is tested on forks of Sepolia and Ethereum mainnet. The fork
tests build their own swap calldata (`testRealBuyThroughTheApiProxy`), and
`scripts/fork-e2e.sh` runs real Trading API responses (live API, real key)
through `ParoleAccount` on a local mainnet fork
([below](#checked-against-the-live-trading-api)). No swap has been made on a
live chain yet; that needs a deployed tree.

The trading agent (`POST /v1/trade` on the runner, or the dashboard's Trading
page) is built to get its price from the Uniswap Trading API, read news as
untrusted (quarantine first), buy a decision over x402 on Hedera, and send the
swap from its `ParoleAccount`:

1. the API returns calldata for the approval proxy (`x-permit2-disabled`)
2. the runner simulates it; a ledger refusal is still sent, so it is visible
   on chain with its reason
3. `ParoleAccount` approves exactly the amount, makes the call, resets the
   approval to 0, and checks the balances moved as promised
4. `ParoleLedger` charges every ancestor and refuses anything over a limit,
   quarantined, or in an asset the tree doesn't allow

Needs `UNISWAP_API_KEY`, `PAROLE_ACCOUNT`, `PAROLE_LEDGER` and `ETH_RPC_URL`
(the trader wallet comes from the key file and is set on the account from the
Wallets page); `UNISWAP_CHAIN_ID` is `11155111` or `1`. `TRADE_MAX_USDC` caps
any single trade. Feedback for Uniswap is in [FEEDBACK.md](FEEDBACK.md).

Every request to `/quote` and `/swap` also carries the Trading API's optional
`x-agent-info` header, set to
`{"decision_origin":"autonomous","integration_name":"parole","version":"0.1.0"}`.
The trade size comes from the model's decision (capped by `TRADE_MAX_USDC`), not
from a person, so the origin is `autonomous`. A unit test checks the header on a
locally built request, and `scripts/fork-e2e.sh` sends the same header and
request body to the live API (Uniswap answered 200; the script does not record
response headers, so we have not checked for `x-agent-info-status`).

### Checked against the live Trading API

`scripts/fork-e2e.sh` starts a local mainnet fork (anvil), deploys the tree
with `DeployQuarantine.s.sol`, and funds the trader `ParoleAccount` with 5
USDC. For each trade it asks the **live** Trading API for `/quote` and `/swap`
with the runner's headers and body and a real API key, checks that `swap.to`
is the approval proxy, then simulates and sends `ParoleAccount.swap` with the
API's calldata unchanged, as the runner does. The API answers are live, but
every transaction is on the local fork; nothing was sent to a live chain. We
ran it twice with the same results. The table shows the first run. Both run
logs are in [`docs/fork-e2e/`](docs/fork-e2e/) ([run 1](docs/fork-e2e/run-1.log),
[run 2](docs/fork-e2e/run-2.log)); they hold no API key.

| Step | Result on the fork |
|---|---|
| 1. Buy 1 USDC of WETH | passed; WETH received equals the quote's output; `spent` went up by 1 USDC at root, `agent.root` and `sub.agent.root`; USDC allowance to the proxy back to 0 |
| 2. Quarantine `sub.agent.root` (the watcher's `setText`), then buy 1 USDC | refused: the simulation reverts with `Refused(Quarantined, "sub.agent.root", "fork-e2e: suspicious post")`; sent anyway, it reverts on chain and nothing is charged |
| 3. Buy 0.40 USDC, still quarantined | passed (under the 0.50 USDC `quarantineSwapMaxPerCall`) |
| 4. Clear, then sell half the WETH | passed; the ledger charged the Chainlink value of the WETH (0.6976 USDC in the first run, 0.6968 in the second), not the USDC received |

With the API's default `hooksOptions`, routes changed between runs. In the
first, the small buys went through a third-party hooked v4 pool with a dynamic
fee (not ParoleHook) and the sell through a v3 pool. In the second, the buys
went through a hookless v4 pool and the sell through that hooked pool. All of
them worked through the proxy. The runner does not set `hooksOptions` yet. What the live API does differently from the docs is in
[FEEDBACK.md](FEEDBACK.md). The script prints each check but does not assert
every receipt status, so read the log rather than the exit code.

### ParoleHook: a Uniswap v4 hook

`ParoleAccount` checks an agent's trades from the account side. `ParoleHook`
checks them from the pool side, for v4 pools created with it:

- **Agents-only pools.** Each pool has a policy, `Open` or `AgentsOnly`. In an
  `AgentsOnly` pool, a swapper that is not a `ParoleAccount` bound in
  `ParoleLedger` is refused (`AgentsOnlyPool`).
- **Mandate check in `beforeSwap`.** The hook asks the router who called it
  (`msgSender()` on Universal Router 2.1.2), but only for routers on its
  trusted list. If that caller is a bound `ParoleAccount`, the hook values the
  input with the account's `valueOf` and runs `ParoleLedger.check`. A
  quarantined agent is refused with `AgentQuarantined(account, blocker,
  detail)`, an agent over a limit with `OverMandate`, and the hook emits
  `MandateHeld` when the swap may go on.
- **Read-only on Parole state.** The hook only calls view functions. The
  charge still happens in `ParoleAccount.swap`, which remains the authority.
- **Exact-output is refused for agents** (`ExactOutputRefused`): before the
  swap the hook can't know what it will cost. `ParoleAccount.swap` is
  exact-input anyway.
- **Owner-only pools.** The owner registers a pool's policy first, and only
  the owner may create the pool (`beforeInitialize` checks the sender).
- **Cost.** About 250k extra gas for an agent swap (the ledger walks three ENS
  levels) and about 6k for any other swapper, both warm, from
  `testGasHookedVersusPlainPoolWarm` run with `-vv` on a mainnet fork.

Limit: a trade sent through the Trading API's approval proxy reaches the
router from the proxy, so the hook sees the proxy, not the agent. Such trades
are refused in `AgentsOnly` pools and not mandate-checked in `Open` pools
(`testApiProxyAgentIsAnUnknownSwapperToTheHook`). So the hook guards direct
Universal Router trades from a `ParoleAccount`; the API path is guarded by
`ParoleAccount` itself. The runner trades through the API today, so only the
fork tests and `HookDemo.s.sol` trade through a hooked pool. The check is also
per hop: in a multi-hop route it sees only its own pool's pair and amount.

Status: 21 unit tests, and 15 of 15 fork tests on a mainnet fork against the
real PoolManager, Universal Router 2.1.2, PositionManager and Chainlink feed.
Not deployed. `contracts/script/DeployHook.s.sol` mines the hook address and
deploys it, and can create and seed a USDC/WETH pool;
`contracts/script/HookDemo.s.sol` runs swap, quarantine, refusal and clear
against it. Both were run only on local forks of mainnet and Sepolia. Steps
are in [MAINNET.md](MAINNET.md#9-optional-the-uniswap-v4-hook).

### Uniswap integration: where to look

| What | Code |
|---|---|
| `ParoleAccount.swap()`: the agent's only entry point | [`ParoleAccount.sol` L170-L220](https://github.com/Manvith-Shetty/Parole/blob/main/contracts/src/ParoleAccount.sol#L170-L220) |
| Balance snapshot before the call | [`ParoleAccount.sol` L185-L189](https://github.com/Manvith-Shetty/Parole/blob/main/contracts/src/ParoleAccount.sol#L185-L189) |
| Balance-change checks after the call: only the input token may leave, at most `amountIn`, at least `minOut` received, loss cap on priced sells, then the ledger charge | [`ParoleAccount.sol` L196-L218](https://github.com/Manvith-Shetty/Parole/blob/main/contracts/src/ParoleAccount.sol#L196-L218) |
| Exact approval, the one call, approval reset to 0 | [`ParoleAccount.sol` L191-L194](https://github.com/Manvith-Shetty/Parole/blob/main/contracts/src/ParoleAccount.sol#L191-L194) and `_allow` [L222-L229](https://github.com/Manvith-Shetty/Parole/blob/main/contracts/src/ParoleAccount.sol#L222-L229) |
| Target allowlist: the mapping, the owner-only setter, the check in `swap` | [L45](https://github.com/Manvith-Shetty/Parole/blob/main/contracts/src/ParoleAccount.sol#L45), [L121-L124](https://github.com/Manvith-Shetty/Parole/blob/main/contracts/src/ParoleAccount.sol#L121-L124), [L179-L180](https://github.com/Manvith-Shetty/Parole/blob/main/contracts/src/ParoleAccount.sol#L179-L180) |
| What the deploy allowlists: Universal Routers through Permit2, the API proxy with a direct approval, WETH with its price feed | [`ParoleTree.sol` L286-L292](https://github.com/Manvith-Shetty/Parole/blob/main/contracts/script/ParoleTree.sol#L286-L292) |
| `ParoleLedger.charge()`: walks the tree and charges every ancestor | [`ParoleLedger.sol` L96-L109](https://github.com/Manvith-Shetty/Parole/blob/main/contracts/src/ParoleLedger.sol#L96-L109), walk in `_evaluate` [L116-L151](https://github.com/Manvith-Shetty/Parole/blob/main/contracts/src/ParoleLedger.sol#L116-L151) |
| Per-name swap checks: quarantine, `allowedServices`, `allowedAssets`, `swapMaxPerCall`, `swapBudget` | [`ParoleLedger.sol` L153-L182](https://github.com/Manvith-Shetty/Parole/blob/main/contracts/src/ParoleLedger.sol#L153-L182) |
| Uniswap addresses per chain (API proxy, Universal Routers, Permit2, tokens, price feed) | [`ParoleTree.sol` L97-L124](https://github.com/Manvith-Shetty/Parole/blob/main/contracts/script/ParoleTree.sol#L97-L124) |
| Quote request body (`EXACT_INPUT`, AMM routes only) and `quote()` | [`uniswap.rs` L69-L87](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/uniswap.rs#L69-L87) |
| `swap()` request | [`uniswap.rs` L89-L92](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/uniswap.rs#L89-L92) |
| Headers on both requests: `x-api-key`, `x-permit2-disabled`, `x-universal-router-version: 2.1.2`, `x-agent-info` | [`uniswap.rs` L94-L104](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/uniswap.rs#L94-L104), header value [L123-L131](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/uniswap.rs#L123-L131) |
| Quote validation: `CLASSIC` only, no `permitData`, Uniswap's `minimumAmount` as the floor | [`uniswap.rs` L137-L164](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/uniswap.rs#L137-L164) |
| Header unit test | [`uniswap.rs` L262-L280](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/uniswap.rs#L262-L280) |
| Model's trade size capped at `TRADE_MAX_USDC` | [`trader.rs` L339-L344](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/bin/agent_runner/trader.rs#L339-L344) |
| `trade()`, the whole path | [`trader.rs` L347-L445](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/bin/agent_runner/trader.rs#L347-L445) |
| Policy dry run: `ParoleLedger.check`, logged as a step. It is not the gate; the ledger refuses on chain | [`trader.rs` L348-L362](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/bin/agent_runner/trader.rs#L348-L362) |
| Quote, then swap calldata | [`trader.rs` L364-L377](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/bin/agent_runner/trader.rs#L364-L377) |
| A target other than the API proxy is flagged. The account's allowlist is what refuses it | [`trader.rs` L387-L389](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/bin/agent_runner/trader.rs#L387-L389) |
| Simulate `ParoleAccount.swap`, decode a ledger refusal | [`trader.rs` L394-L417](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/bin/agent_runner/trader.rs#L394-L417) |
| Send it (a refused swap is still sent, so the refusal is on chain) | [`trader.rs` L419-L444](https://github.com/Manvith-Shetty/Parole/blob/main/crates/agent/src/bin/agent_runner/trader.rs#L419-L444) |
| Fork test: a real buy through the API proxy and Universal Router 2.1.2, allowance back to 0, root charged | [`ParoleTreeFork.t.sol` L167-L181](https://github.com/Manvith-Shetty/Parole/blob/main/contracts/test/ParoleTreeFork.t.sol#L167-L181) |
| Live check: real Trading API answers sent through `ParoleAccount.swap` on a local mainnet fork | [`scripts/fork-e2e.sh`](https://github.com/Manvith-Shetty/Parole/blob/main/scripts/fork-e2e.sh), run logs [`docs/fork-e2e/run-1.log`](https://github.com/Manvith-Shetty/Parole/blob/main/docs/fork-e2e/run-1.log) and [`run-2.log`](https://github.com/Manvith-Shetty/Parole/blob/main/docs/fork-e2e/run-2.log) |
| ParoleHook: hook flags, and the deploy refusing an address without them | [`ParoleHook.sol` L17](https://github.com/Manvith-Shetty/Parole/blob/main/contracts/src/ParoleHook.sol#L17), [`ParoleHook.sol` L56](https://github.com/Manvith-Shetty/Parole/blob/main/contracts/src/ParoleHook.sol#L56) |
| ParoleHook: pool policy per pool id, owner-only `setPolicy` | [`ParoleHook.sol` L24](https://github.com/Manvith-Shetty/Parole/blob/main/contracts/src/ParoleHook.sol#L24), [`ParoleHook.sol` L79-L85](https://github.com/Manvith-Shetty/Parole/blob/main/contracts/src/ParoleHook.sol#L79-L85) |
| ParoleHook: who is swapping, asked only of trusted routers (`msgSender()`) | [`ParoleHook.sol` L91-L98](https://github.com/Manvith-Shetty/Parole/blob/main/contracts/src/ParoleHook.sol#L91-L98) |
| ParoleHook: only the owner may create a registered pool | [`ParoleHook.sol` L100-L107](https://github.com/Manvith-Shetty/Parole/blob/main/contracts/src/ParoleHook.sol#L100-L107) |
| ParoleHook: `beforeSwap`, agents-only gate | [`ParoleHook.sol` L109-L122](https://github.com/Manvith-Shetty/Parole/blob/main/contracts/src/ParoleHook.sol#L109-L122) |
| ParoleHook: mandate check (exact-output refused, input valued by the account, `ParoleLedger.check`, `MandateHeld`) | [`ParoleHook.sol` L124-L135](https://github.com/Manvith-Shetty/Parole/blob/main/contracts/src/ParoleHook.sol#L124-L135) |
| ParoleHook unit test: the ledger is only read (STATICCALL) | [`ParoleHook.t.sol` L335-L347](https://github.com/Manvith-Shetty/Parole/blob/main/contracts/test/ParoleHook.t.sol#L335-L347) |
| ParoleHook fork test: a healthy agent swaps through the real Universal Router, `MandateHeld` emitted | [`ParoleHookFork.t.sol` L297-L308](https://github.com/Manvith-Shetty/Parole/blob/main/contracts/test/ParoleHookFork.t.sol#L297-L308) |
| ParoleHook fork test: a quarantined agent is stopped inside the hook, nothing charged | [`ParoleHookFork.t.sol` L364-L379](https://github.com/Manvith-Shetty/Parole/blob/main/contracts/test/ParoleHookFork.t.sol#L364-L379) |
| ParoleHook fork test: through the API proxy the agent is an unknown swapper | [`ParoleHookFork.t.sol` L403-L419](https://github.com/Manvith-Shetty/Parole/blob/main/contracts/test/ParoleHookFork.t.sol#L403-L419) |
| ParoleHook fork test: gas with and without the hook | [`ParoleHookFork.t.sol` L452-L481](https://github.com/Manvith-Shetty/Parole/blob/main/contracts/test/ParoleHookFork.t.sol#L452-L481) |
| Hook deploy: mine the address, deploy, optionally register, create and seed a pool | [`DeployHook.s.sol` L52-L129](https://github.com/Manvith-Shetty/Parole/blob/main/contracts/script/DeployHook.s.sol#L52-L129) |
| Hook demo steps: fund, swap, quarantine, refused, clear | [`HookDemo.s.sol` L73-L84](https://github.com/Manvith-Shetty/Parole/blob/main/contracts/script/HookDemo.s.sol#L73-L84) |

## Demo (≤5 min), all from the dashboard

This is the flow the dashboard is built for. Steps 1 to 6 and step 9 are the
September flow, which ran on Hedera testnet with the September tree. Steps 7
and 8 are new for this event. They have run only locally and on forks of Sepolia and
mainnet, so there are no public transactions for them yet.

1. **Overview**: the tree, the treasury's USDC balance, the HCS trail.
2. **Give `sub.agent.root` an inference task**: four providers are discovered
   on the HCS registry, three quote per token, Parole approves the cheapest
   (every check ✓), the agent pays it over x402, Blocky402 settles USDC on
   Hedera, the result comes back, and the receipt is confirmed on HCS.
3. **Give it a compute task**: the job is planned and quoted, and Parole denies
   it: compute isn't in `sub.agent.root`'s `allowedServices`. Nothing is
   signed. **Policies → simulator** shows the same decision without a task.
4. **Give `agent.root` "Run a Redis cache for 10 minutes"**: approved, paid, and
   a real container starts; watch it count down in Services → Running now, add
   5 minutes (another checked payment), or let it expire.
5. **Revoke `root`** (one `unregister` tx, no loop over children): the next run
   is blocked naming `root`, and the running container is torn down within
   seconds ("its agent's authority was revoked", on HCS). Restore it.
6. **Autopilot**: switch it on and click "Kill the Redis cache". The watcher
   sees the cache exit and the API turn unhealthy; `sub.agent.root` pays a
   model, which names the cache (not the API) as the cause; `agent.root` pays
   for `start cache`; the watcher confirms and the page shows the time to fix.
   Before `ops` is granted, the repair is denied and autopilot pauses.
7. **Poison the logs**: the injection lands in the logs, the diagnoser is
   quarantined before reading them, the injected repair is refused, and the
   clean diagnosis fixes the cache.
8. **Trade**: a small swap passes; a swap after a quarantine is cut down to
   `quarantineSwapMaxPerCall` and refused on chain, with the reason in the
   reverted transaction (on Etherscan once it runs on a live network).
9. **Activity**: the whole trail, replayed from HCS.

Mandates are text records: `budget`, `maxPerCall`, `ratePerMinute`,
`allowedServices`, `allowedAssets`, `swapBudget`, `swapMaxPerCall`,
`quarantined`, `quarantineAllows`, `quarantineMaxPerCall`,
`quarantineSwapMaxPerCall`, `signer`. The deploy script also writes a
`description` and an ENSIP-26 `agent-context` record on each name, so 14 text
records per name in all.

## License and AI use

Parole is MIT licensed, see [LICENSE](LICENSE). How AI tools were used to build it is in
[AI-USAGE.md](AI-USAGE.md).
