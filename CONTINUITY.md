# What's new in Parole for Agentic Markets

Parole was first built in September 2026 (last commit before this event:
[`c7e14ca`](https://github.com/Manvith-Shetty/Parole/commit/c7e14ca)). Everything
listed under "New" was built during ETHGlobal Agentic Markets (December 2026,
submissions closed 6 Dec). The full diff is `git diff c7e14ca..main`, or on GitHub:
<https://github.com/Manvith-Shetty/Parole/compare/c7e14ca...main>.
The new work was committed on 5 and 6 Dec in batches, so several commits share a
timestamp; the compare link shows the full diff.

## In one sentence

September's Parole made an agent ask a gateway before it paid. The new Parole takes
an agent's power to pay **and to trade** away the moment it reads something it
shouldn't trust, and the check now sits where the money actually moves: in the
agent's own trading account on Ethereum and in every payment check on Hedera. It is
built for the production ENSv2 contracts and fork-tested against them on Sepolia and
Ethereum mainnet. Nothing from this event is deployed on a live network yet.

## Before (September 2026)

| Piece | What it did |
|---|---|
| ENSv2 mandate tree on Sepolia | `root → agent → sub`, budgets and expiries as text records, children minted strictly inside their parent (`MandateRegistrar`) |
| Policy engine (`crates/mandate`) | Six checks on every ancestor before any x402 payment: active, within authority, per-call limit, service, asset, not expired |
| Hedera payments | x402 pay-per-token inference, compute and repairs, settled in USDC (HTS `0.0.429274`) by Blocky402 |
| Hedera audit | HCS topic for provider discovery, receipts and refusals |
| Hedera scheduled transactions | An HBAR allowance drip (`allowance_drip.rs`) |
| Autopilot | Three agents keep a Docker stack alive: detect, diagnose (pays for inference), repair (pays for fixes) |

Known gaps at the time (from the old README): one shared wallet for all agents,
two payments at the same instant could both pass, `ratePerMinute` not enforced,
and nothing stopped an agent acting on text it had read from outside. The last
three are fixed below. The shared wallet is replaced by one Hedera account per
agent with an HTS allowance from a treasury (built and unit-tested, not run on a
live Hedera network; with `PAROLE_AGENT_ACCOUNTS=off` every agent pays from the treasury, as in September).

## New (Agentic Markets)

| Piece | Where | Status |
|---|---|---|
| **Quarantine** as an on-chain record: `quarantined` on any name blocks spending and trading at that name and everything under it, with the reason (where the untrusted text came from) kept | `crates/mandate/src/guard.rs`, `contracts/src/ParoleLedger.sol` | built, tested |
| **Watcher key** that can write only `quarantined` (ENSv2 Enhanced Access Control); it can freeze and clear an agent but can't raise any limit | `contracts/script/DeployQuarantine.s.sol`, `crates/mandate/src/quarantine.rs` | built, fork-tested |
| **ParoleAccount**: the agent's trading account holds the funds; the agent's key can only call `swap`, and each swap is checked on its *results* (balance changes), so any Uniswap route works | `contracts/src/ParoleAccount.sol` | built, tested on Sepolia and mainnet forks against the real Universal Router |
| **ParoleLedger**: swap spending charged against every ancestor's `swapBudget` / `swapMaxPerCall`, with tokens limited to `allowedAssets`, read live from the ENS tree | `contracts/src/ParoleLedger.sol` | built, tested |
| Mock-mode quarantine endpoint for local demos | `POST /v1/mandate/quarantine` | built |
| **Quarantine shrinks instead of freezing**: while quarantined, only `quarantineAllows` services up to `quarantineMaxPerCall` pass (agents may still pay to think; repairs and big trades are refused) | `ParoleLedger.sol`, `crates/mandate/src/guard.rs` | built, tested on both rails |
| **Taint follows the data in Autopilot**: log lines are untrusted, so the diagnoser is quarantined before reading them; a plan written from them quarantines the repair agent, whose repair is then refused; a clean diagnosis from structured health alone decides what's bought, and what the tainted plan wanted extra is recorded as dropped | `crates/agent/src/bin/agent_runner/autopilot.rs`, `taint.rs` | built, unit-tested |
| **A realistic injection path**: the demo API logs unknown routes (decoded), so anyone can write into the logs with one request; `poison-logs` chaos does exactly that, then kills the cache | `demo/shop/api.py`, `crates/gateway/src/ops.rs` | built |
| **Uniswap Trading API client** for contract swappers (`x-permit2-disabled`, AMM routes, Uniswap's own `minimumAmount` as the account's floor, and the optional `x-agent-info` header with `decision_origin: autonomous` on `/quote` and `/swap`) | `crates/agent/src/uniswap.rs` | built, unit-tested (the header on a locally built request); the same requests, header included, sent to the live API with a real key by `scripts/fork-e2e.sh` (200 OK) |
| **ParoleAccount target allowlist**: Universal Routers via one-block Permit2, the Uniswap API proxy via an exact approval reset to 0 in the same transaction | `contracts/src/ParoleAccount.sol` | built, fork-tested through the real proxy and Universal Router 2.1.2, with test-built calldata and with live Trading API calldata on a local mainnet fork |
| **Trading agent**: Uniswap quotes as trusted market data, news as untrusted text (quarantine first), a decision bought over x402 on Hedera, the trade sent from its ParoleAccount on Sepolia or mainnet (refusals are mined so they're visible), then a clean prices-only decision | `crates/agent/src/bin/agent_runner/trader.rs`, `POST /v1/trade` | built, unit-tested; not run against a live chain yet (needs a deployed tree) |

### Hardening and mainnet (second half of the event)

| Piece | Where | Status |
|---|---|---|
| **Port to production ENSv2** (ENS's production contracts on Ethereum mainnet and Sepolia): `resolve(name, text(...))` reads, `setText(bytes name, ...)` writes, records seeded at resolver creation, watcher delegation with `grantSetterRoles` | `contracts/src/EnsText.sol`, `contracts/script/ParoleTree.sol`, `crates/mandate/src/ens.rs`, `quarantine.rs`, `frontend/src/lib/live` | built, fork-tested on Sepolia and mainnet, Rust reader and watcher tested against a deployed tree on a Sepolia fork |
| **One deploy script for Sepolia and mainnet**, addresses and limits picked by chain id, small limits on mainnet | `contracts/script/DeployQuarantine.s.sol` | dry run on a mainnet fork: about 15.0M gas (forge's padded estimate; about 11.5M unpadded), 35 transactions |
| **Payment requests authorized by the agent's key**: a `signer` record per name; the runner signs `parole:{quote}:{agent}` with that agent's signer key and the gateway checks it (always on mainnet). With agent accounts on (the default) the USDC also comes from the agent's own Hedera account; with them off, from the one runner wallet | `crates/mandate/src/signing.rs`, `crates/gateway/src/mandate_guard.rs` | built, tested |
| **No double spend under concurrency**: approved payments are held against every ancestor's budget until settled or released | `crates/gateway/src/ledger.rs` | built, tested |
| **`ratePerMinute` enforced** from the last 60 seconds of consensus-timestamped spend | `crates/mandate/src/guard.rs` | built, tested |
| **Fail closed**: an unreadable chain means "unavailable" (never "revoked", never paid); a failed quarantine write skips the tainted step | `guard.rs`, `autopilot.rs`, `trader.rs` | built, tested |
| **Admin token** on container stop, chaos and mock-mandate routes; required on mainnet; never shipped in the dashboard bundle | `crates/gateway/src/routes.rs`, `frontend` | built |
| **Price-checked sells**: Chainlink feed per asset, `maxLossBps`, stale-price refusal; only the input token may leave the account | `contracts/src/ParoleAccount.sol` | built, 4 unit tests on sells and prices (no feed, charged at the feed's value, loss over the limit, stale price), mainnet fork sell test |
| **ENSIP-26 agent records**: the deploy script writes an `agent-context` text record on each name (what the name is, which ParoleAccount it goes with (none for `root`), which limits apply), and the dashboard shows it on the Permissions tab. ENSIP-26 is a draft. No `agent-endpoint[...]` record is written, because there is no public endpoint | `contracts/script/ParoleTree.sol`, `frontend/src/pages/AgentDetail.tsx` | built, fork-tested (`testAgentContextRecordsResolve`) on Sepolia and mainnet; the dashboard read is built but not yet run against a deployed tree |
| **ParoleHook**: a Uniswap v4 hook. Pools can be agents-only, and `beforeSwap` asks the trusted router for the real caller (`msgSender()`) and runs `ParoleLedger.check` for a bound `ParoleAccount` (read-only; the account's charge stays the authority). Exact-output is refused for agents, only the owner may create pools, about 250k extra gas per agent swap. Trades through the Trading API's approval proxy look like the proxy to the hook, so it guards direct router trades only. Deploy and demo scripts included | `contracts/src/ParoleHook.sol`, `ParoleV4.sol`, `contracts/script/DeployHook.s.sol`, `HookDemo.s.sol`, `contracts/test/ParoleHook.t.sol`, `ParoleHookFork.t.sol` | built, 21 unit tests, 15 of 15 fork tests on a mainnet fork; deploy and demo scripts run only on local mainnet and Sepolia forks; not deployed |
| **One Hedera account per agent**: the runner's wallet is a treasury; it opens each agent's account from an ECDSA key alias, approves a USDC allowance equal to the ENS `budget` left (`CryptoApproveAllowance`), shrinks it to `quarantineMaxPerCall` on quarantine and restores it on clear; the agent pulls what it needs with an approved transfer it pays for, then pays x402 from its own account; each change goes to HCS as `parole.allowance.v1`; `PAROLE_AGENT_ACCOUNTS` (on by default), `PAROLE_AGENT_HBAR` (2) | `crates/agent/src/bin/agent_runner/accounts.rs`, `main.rs`, `crates/common/src/mirror.rs`, `hedera_wallet.rs`, `crates/mandate/src/keys.rs`, `frontend/src/components/wallets/AgentAccounts.tsx` | built, unit-tested (16 tests in `accounts.rs`); not run on a live Hedera network |
| **Live Trading API check on a fork**: `/quote` and `/swap` from the live API (real key), executed through `ParoleAccount.swap` on a local mainnet fork: an allowed 1 USDC buy, a 1 USDC buy refused under quarantine with `Refused(Quarantined, "sub.agent.root", ...)`, 0.40 USDC still allowed, and a Chainlink-priced sell | `scripts/fork-e2e.sh`, logs in `docs/fork-e2e/` | run twice on a local mainnet fork, same results both times; no live-chain transaction |
| **Registrar locked down**: only the owner or a named minter can mint, and only into the parent's real subregistry | `contracts/src/MandateRegistrar.sol` | built, tested |
| **Quarantines on HCS** (`parole.quarantine.v1`): who, why, and the Ethereum tx, published by the runner | `crates/agent/src/bin/agent_runner/taint.rs` | built, message unit-tested; not yet published live (needs a funded Hedera wallet and topic) |
| **Parole dates on Hedera**: a quarantine books a long-term scheduled transaction (HIP-423: `expiration_time` and `wait_for_expiry`) that posts `parole.release.v1` to the HCS topic after `PAROLE_RELEASE_SECS` (900 by default, 0 turns it off); the runner reads it from the mirror node, checks there that a schedule it booked posted it at the parole date, and clears the quarantine, or books a new date if the current incident or a trading pass still holds the agent; it acts only on the newest date it knows for the agent, from memory or, after a restart, from the HCS messages; a replaced date's schedule is deleted while the runner is up; the dashboard shows the date and a HashScan schedule link | `crates/agent/src/bin/agent_runner/parole.rs`, `taint.rs`, `frontend/src/components/agents/ParoleDateCard.tsx` | built, 17 unit tests; not run on a live Hedera network |
| **Hedera mainnet presets**: the gateway already picked USDC and its mirror from `HEDERA_NETWORK` in September; now the Blocky402 mainnet facilitator is picked too, the runner and its generated wallets pick the mainnet mirror and USDC `0.0.456858` the same way, and mock mandates are refused on mainnet | `crates/gateway/src/env.rs`, `main.rs`, `crates/common/src/mirror.rs`, `hedera_wallet.rs` | built |
| **Mainnet runbook** and env templates | `MAINNET.md`, `crates/*/.env.mainnet.example` | written |
| **No private keys in env**: your browser wallet is root and deploys with `--account`/`--ledger`; every other wallet (watcher, trader, per-agent signers, the Hedera treasury and one Hedera account key per agent) comes from one seed in a key file on the server, and the services refuse to start if a raw key is in their environment | `crates/mandate/src/keys.rs`, `crates/common/src/hedera_wallet.rs` | built, tested |
| **Wallets page**: one "Authorize" from root writes the `signer` records, grants the watcher role (revoking older watchers), sets the trader on the `ParoleAccount` and sends gas; Hedera wallets activate themselves once funded; the HCS topic is created from the page | `frontend/src/pages/Wallets.tsx`, `/v1/wallets`, `/v1/admin/topic` | built, end to end on a mainnet fork |
| **Testnet / Mainnet switch** in the dashboard top bar, each network with its own gateway, runner, tree and admin tokens | `frontend/src/lib/config.ts`, `Topbar.tsx` | built |
| **AI provider from the dashboard**: Claude, OpenAI, Hugging Face or any OpenAI-compatible server; the key and model are checked, saved next to the key file, swapped in live, shown masked, and only accepted behind the admin token | `crates/common/src/ai.rs`, Settings page | built, tested against mock providers |

### What changed on Hedera

Reused from September: HCS, HTS USDC, x402 settled by Blocky402, plain
scheduled transactions (the HBAR allowance drip) and the mirror node. New in
this event: long-term scheduled transactions (HIP-423) with
`ScheduleDeleteTransaction`, HTS token allowances (`CryptoApproveAllowance`),
approved token transfers, and one account per agent created from its key
alias:

- **Generated wallets.** Hedera wallets come from the same seed as every other
  Parole wallet and activate themselves once funded (the account is created when
  HBAR arrives, then Parole associates it with USDC). Before, one shared key sat
  in `.env`.
- **One account per agent.** The runner's wallet is now a treasury. It sends
  `PAROLE_AGENT_HBAR` to each agent key's ECDSA alias (Hedera creates the
  account), approves a USDC allowance equal to the agent's ENS `budget` left,
  shrinks it to `quarantineMaxPerCall` when the agent is quarantined and
  restores it on clear. Before paying, the agent pulls the shortfall with an
  approved transfer it signs and pays for, then pays from its own account.
  Each change is published as `parole.allowance.v1`. Limits: the allowance is
  a total while `quarantineMaxPerCall` is per call; an ancestor's quarantine
  does not shrink a descendant's allowance; USDC already in an agent's account
  is not clawed back.
- **Quarantine audit messages** on HCS (`parole.quarantine.v1`), next to the
  receipts and refusals.
- **Parole dates.** September's allowance drip used plain scheduled
  transactions, timed by a loop in the program and run as soon as they were
  signed. Now a quarantine books a long-term scheduled transaction
  (`expiration_time` and `wait_for_expiry`) that carries an HCS message,
  `parole.release.v1`, and runs at the parole date. A replaced date's schedule
  is deleted (`ScheduleDeleteTransaction`). The runner reads the release from
  the mirror node and does the clearing itself; Hedera only posts the message.
- **Rate limits from consensus timestamps**: `ratePerMinute` counts spend by the
  HCS consensus time of each receipt.
- **In-flight reservations**: an approved payment holds budget at every ancestor
  until it settles or is released.
- **Mainnet presets**: the facilitator, and the runner's mirror and USDC, now follow `HEDERA_NETWORK` (the gateway's mirror and USDC already did).

None of this has run on a live Hedera network yet. The September testnet accounts
and topic (`0.0.10492140`, `0.0.10499031`, `0.0.10494264`) were last active on
2026-09-18.

### Test results

- `forge test`: 10 registrar, 31 ParoleAccount/ParoleLedger and 21 ParoleHook unit tests, all passing (62
  passed). The 25 fork tests (10 `ParoleTreeFork`, 15 `ParoleHookFork`) show as skipped when there is no
  fork.
- `forge test --match-contract ParoleTreeFork --fork-url <rpc>`: 10 of 10 on a **mainnet** fork, and 9
  passed plus 1 skipped on a Sepolia fork (the skipped one is the mainnet-only Chainlink sell test). The
  suite includes `testOwnerCanSwapTheWatcher` (root grants a new watcher and revokes the old one) and
  `testAgentContextRecordsResolve` (the ENSIP-26 records read back). Each run builds the full tree on a fork of the production ENSv2 contracts and checks the records,
  the watcher's single-key grant, the registrar refusing strangers and richer children, a real buy through
  the Uniswap API proxy and Universal Router 2.1.2 (allowance back to 0; the swap calldata is built in
  the test, `testRealBuyThroughTheApiProxy`), quarantine shrinking trades on
  chain, a Chainlink-priced sell on mainnet, and one `unregister` stopping all trading.
- `forge test --match-contract ParoleHookFork --fork-url <mainnet rpc>`: 15 of 15 on a **mainnet** fork,
  against the real PoolManager, Universal Router 2.1.2, PositionManager and Chainlink feed: healthy buys
  and sells with `MandateHeld`, a quarantined or over-mandate agent stopped inside the hook, a stranger
  refused in an agents-only pool and let through in an open one, a stranger unable to create a registered
  pool, the API-proxy path seen as an unknown swapper, the deploy script's liquidity step, and gas.
- `scripts/fork-e2e.sh`: live Trading API answers (real key) sent unchanged through `ParoleAccount.swap` on a
  local mainnet fork. An allowed 1 USDC buy, a 1 USDC buy refused under quarantine (decoded `Refused`,
  nothing charged), 0.40 USDC still allowed, and a sell charged at its Chainlink value. Run twice with the
  same results (logs in `docs/fork-e2e/`). All transactions were on the fork.
- `cargo test --workspace`: 140 test functions, 134 passed, 0 failed, 6 ignored. By crate: mandate 29, gateway 24 + 1, runner 48,
  agent library 11, common 18, meter 3. The 6 ignored need the network, Docker or a live chain (3 are the
  `live_sepolia` tests below).
- `cargo test -p mandate --test live_sepolia -- --ignored` against a tree deployed by `DeployQuarantine`
  on a Sepolia fork: the guard walks `root → agent.root → sub.agent.root`, and the watcher quarantines
  and clears the leaf through the real resolver.
- End to end on a local fork of **Ethereum mainnet**: `DeployQuarantine` broadcast (35 transactions), the
  same live tests against that tree, the gateway with `HEDERA_NETWORK=mainnet MANDATE_MODE=ens` (unsigned
  and wrongly signed payments refused with `not_signed`, a signed one answered with a 402 for USDC
  `0.0.456858` and Blocky402's mainnet fee payer, admin routes 401 without the token), the runner refusing
  to start on mainnet without `RUNNER_TOKEN`, and the dashboard loaded headless showing all twelve records
  per name with no console errors. That run was before the `agent-context` record was added; the script
  now writes 14 text records per name (the 12 mandate keys, `description` and `agent-context`).
- The key-free setup on the same mainnet fork: deploy with no private key in env, the runner and gateway
  started with only a key file (and refusing to start with `WATCHER_KEY` set), then one "Authorize" from the
  Wallets page (nine transactions); afterwards the live tests pass with the generated watcher and signers.
- AI providers: unit tests check the Claude request (`x-api-key`, `anthropic-version`, low effort, refusal
  fallbacks, text blocks, refusals and token-budget stops) and the OpenAI-compatible one against a local mock
  server; the runner and gateway were connected to a mock provider from the Settings page in a headless
  browser and switched without a restart. No real provider key was used.

## Roadmap after the hackathon

In order. The Hedera items close the limits listed under "What changed on Hedera" and in the README.

| # | Item | Why |
|---|---|---|
| 1 | **Hedera testnet run with HashScan links**: open agent accounts, set and shrink an allowance, one approved pull, one x402 payment from an agent account, one parole date that fires, one deleted schedule | none of the new Hedera code has run on a live network |
| 2 | **Persist schedule ids** (pending parole dates) next to the key file | today they are in memory only, so after a restart an old schedule is not deleted |
| 3 | **Ancestor-aware allowances**: shrink a descendant's allowance when an ancestor is quarantined or its budget runs low | today only the agent's own record sets its allowance; the gateway covers ancestors |
| 4 | **Scheduled allowance refills** (HIP-423) instead of the HBAR drip loop, and a sweep of unused USDC back to the treasury on quarantine | the drip is still timed by a loop in the program, and USDC already in an agent account is not clawed back |
| 5 | **Keys out of the runner**: agent account keys in a KMS, or threshold keys on agent accounts | the treasury and agent keys share one key file today |
| 6 | **Provider registry on HCS that other agents can use** (HCS-10 or Hedera Agent Kit interop) | discovery today reads Parole's own announce messages only |
| 7 | **Mount the tree under a real `.eth` name** | so the Universal Resolver and other ENS apps can read mandates |
| 8 | **Signed Uniswap quotes or a TWAP check** | so sells work on chains with no Chainlink feed |
| 9 | **Mandates for more rails**: the same `ParoleLedger` check for other DEX routers and for x402 on EVM chains | one mandate for every place an agent can move money |
