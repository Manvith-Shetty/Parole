# Parole

**Spending and trading limits for AI agents, written into ENS names and checked before every payment and every swap.**

Parole is our continuity entry for ETHGlobal Agentic Markets. Each AI agent
gets an ENS name, and the name holds its limits: how much it may spend, how
much it may trade, and on what. When an agent is about to read untrusted text
(logs, news, a web page), a watcher puts its name in quarantine and its limits
shrink until a clean decision is made. Payments go over x402 on Hedera. Trades
go to Uniswap from an on-chain account that checks every swap against the
limits.

- Hosted dashboard: <https://leash-infra.vercel.app/>. No live tree or backend
  is behind it yet. The dashboard in this repo opens with labelled sample data
  until a live tree is configured.
- [September 2026 demo video](https://youtu.be/xX7pC6oQz9Y) (before this event,
  when the project was called Leash)
- What changed during this event, in detail: [CONTINUITY.md](CONTINUITY.md)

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
  timestamps, budget holds for payments in flight, and mainnet presets.
- **No private keys in env**, payments signed by each agent's own key, and a
  dashboard with a Wallets page and a Testnet / Mainnet switch.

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
  and trade until a clean decision is made.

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
| Uniswap Trading API approval proxy | `0x0000000085E102724e78eCd2F45DC9cA239Affad` | `0x0000000085E102724e78eCd2F45DC9cA239Affad` |
| Uniswap Universal Router 2.1.2 | `0x23617e59A5925b2A4Bf75d73ff6711cD0b29De85` | `0x7E4f6c5e954Da5c61B3423D81E2277431Ac043f3` |
| Older Universal Router, also allowlisted | (same as above) | `0x3A9D48AB9751398BbFa63ad67599Bb04e4BdF98b` |
| Permit2 | `0x000000000022D473030F116dDEE9F6B43aC78BA3` | `0x000000000022D473030F116dDEE9F6B43aC78BA3` |
| USDC | `0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48` | `0x1c7D4B196Cb0C7B01d743Fbc6116a902379C7238` |
| WETH | `0xC02aaA39b223FE8D0A0e5C4F27eAD9083C756Cc2` | `0xfFf9976782d46CC05630D1f6eBAb18b2324d6B14` |
| Chainlink ETH/USD (for sells) | `0x5f4eC3Df9cbd43714FE2740f5E3616155c5b8419` | left unset |

On Sepolia the price feed is left unset on purpose. Chainlink has ETH/USD
there (`0x694AA1769357215DE4FAC081bf1f309aDC325306`), but Sepolia's USDC/WETH
pool trades about 97% away from it, so every swap would fail the loss check.
Buys are charged by their USDC outflow, and sells are refused.

All of these come from `_net` in
[`contracts/script/ParoleTree.sol`](contracts/script/ParoleTree.sol#L97-L124).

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

Last run: 92 passed, 0 failed, 6 ignored. The ignored ones need the network,
Docker or a live chain. By crate: mandate 28 (plus 3 ignored live tests),
gateway 24 + 1 (2 ignored, they need Docker), agent runner 15, agent library
11, common 10 (1 ignored), meter 3.

Plain `forge test` runs the contract unit tests: 41 passed, with the 10 fork
tests reported as skipped. The fork tests (`ParoleTreeFork`) need a fork URL,
so run them on their own against mainnet or Sepolia. Last run: 10 of 10 on a
mainnet fork, and 9 passed plus 1 skipped on a Sepolia fork (the skipped one is
the mainnet-only Chainlink sell test):

```sh
cd contracts
forge test
forge test --match-contract ParoleTreeFork --fork-url https://ethereum-rpc.publicnode.com
forge test --match-contract ParoleTreeFork --fork-url https://ethereum-sepolia-rpc.publicnode.com
```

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
was on 2026-09-18. The new build makes its own Hedera wallets from the key file
(see below), so a fresh run pays from new accounts. Quarantine
messages (`parole.quarantine.v1`) have not been published to a live topic yet.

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
  Both make the agents' Hedera wallet from the seed in their key file
  (`PAROLE_KEY_FILE`, `.parole/keys.json` by default). No key goes in env, and
  the browser never sees it.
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
   Hedera wallet shown (runner and gateway). Hedera creates the account when
   the HBAR arrives, and Parole then opens it to USDC by itself. After that,
   send testnet USDC to the runner's wallet. The HCS topic can be created from
   the same page; put its ID in `HCS_TOPIC_ID` on both services and restart
   them.

6. Overview → "Run a paid request".

Or run one purchase from the terminal: `cd crates/agent && cargo run -p agent --bin agent`.
It uses the same key file, so it pays from the same wallet as the runner.

### The policy engine

Parole decides; the agent only asks. Before any price is named, the gateway's
policy engine (`crates/mandate`, `MandateGuard`) walks the agent's ENS chain
root to leaf and runs these checks against every node:

| Check | Rule |
|---|---|
| Agent active | the name resolves in the tree |
| Signed by the agent | when the name has a `signer` record (always on mainnet), the request carries that key's signature over `parole:{quote}:{agent}` |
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
- the record is cleared (`0`) only after a decision made from trusted data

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

## Trading on Uniswap

Status: this path is tested on forks of Sepolia and Ethereum mainnet, with
real buys through the Uniswap API proxy and Universal Router 2.1.2 on each
fork. No live Trading API call and no live swap has been made yet; that needs
a Uniswap API key and a deployed tree.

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
locally built request. It has not been sent to Uniswap yet, since no live call
has been made.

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

## Demo (≤5 min), all from the dashboard

This is the flow the dashboard is built for. Steps 1 to 6 and step 9 are the
September flow, which ran on Hedera testnet with the September tree. Steps 7
and 8 are new for this event. They have run only locally and on forks of Sepolia and
mainnet, so there are no public transactions for them yet.

1. **Overview**: the tree, the shared wallet's USDC balance, the HCS trail.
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
