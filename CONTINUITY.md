# What's new in Parole for Agentic Markets

Parole was first built in September 2026 (last commit before this event:
[`c7e14ca`](https://github.com/Manvith-Shetty/Parole/commit/c7e14ca)). Everything
listed under "New" was built during ETHGlobal Agentic Markets (3 to 10 Dec 2026).
The full diff is `git diff c7e14ca..main`, or on GitHub:
<https://github.com/Manvith-Shetty/Parole/compare/c7e14ca...main>.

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
and nothing stopped an agent acting on text it had read from outside.

## New (Agentic Markets)

| Piece | Where | Status |
|---|---|---|
| **Quarantine** as an on-chain record: `quarantined` on any name blocks spending and trading at that name and everything under it, with the reason (where the untrusted text came from) kept | `crates/mandate/src/guard.rs`, `contracts/src/ParoleLedger.sol` | built, tested |
| **Watcher key** that can write only `quarantined` (ENSv2 Enhanced Access Control); it can freeze and clear an agent but can't raise any limit | `contracts/script/DeployQuarantine.s.sol`, `crates/mandate/src/quarantine.rs` | built, fork-tested |
| **ParoleAccount**: the agent's trading account holds the funds; the agent's key can only call `swap`, and each swap is checked on its *results* (balance changes), so any Uniswap route works | `contracts/src/ParoleAccount.sol` | built, tested on a Sepolia fork against the real Universal Router |
| **ParoleLedger**: swap spending charged against every ancestor's `swapBudget` / `swapMaxPerCall`, with tokens limited to `allowedAssets`, read live from the ENS tree | `contracts/src/ParoleLedger.sol` | built, tested |
| Mock-mode quarantine endpoint for local demos | `POST /v1/mandate/quarantine` | built |
| **Quarantine shrinks instead of freezing**: while quarantined, only `quarantineAllows` services up to `quarantineMaxPerCall` pass (agents may still pay to think; repairs and big trades are refused) | `ParoleLedger.sol`, `crates/mandate/src/guard.rs` | built, tested on both rails |
| **Taint follows the data in Autopilot**: log lines are untrusted, so the diagnoser is quarantined before reading them; a plan written from them quarantines the repair agent, whose repair is then refused; a clean diagnosis from structured health alone decides what's bought, and what the tainted plan wanted extra is recorded as dropped | `crates/agent/src/bin/agent_runner/autopilot.rs`, `taint.rs` | built, unit-tested |
| **A realistic injection path**: the demo API logs unknown routes (decoded), so anyone can write into the logs with one request; `poison-logs` chaos does exactly that, then kills the cache | `demo/shop/api.py`, `crates/gateway/src/ops.rs` | built |
| **Uniswap Trading API client** for contract swappers (`x-permit2-disabled`, AMM routes, Uniswap's own `minimumAmount` as the account's floor, and the optional `x-agent-info` header with `decision_origin: autonomous` on `/quote` and `/swap`) | `crates/agent/src/uniswap.rs` | built, unit-tested (the header on a locally built request); live calls pending an API key, so Uniswap has not seen the header yet |
| **ParoleAccount target allowlist**: Universal Routers via one-block Permit2, the Uniswap API proxy via an exact approval reset to 0 in the same transaction | `contracts/src/ParoleAccount.sol` | built, fork-tested through the real proxy and Universal Router 2.1.2 |
| **Trading agent**: Uniswap quotes as trusted market data, news as untrusted text (quarantine first), a decision bought over x402 on Hedera, the trade sent from its ParoleAccount on Sepolia (refusals are mined so they're visible), then a clean prices-only decision | `crates/agent/src/bin/agent_runner/trader.rs`, `POST /v1/trade` | built, unit-tested; live run pending keys |

### Hardening and mainnet (second half of the event)

| Piece | Where | Status |
|---|---|---|
| **Port to production ENSv2** (ENS's production contracts on Ethereum mainnet and Sepolia): `resolve(name, text(...))` reads, `setText(bytes name, ...)` writes, records seeded at resolver creation, watcher delegation with `grantSetterRoles` | `contracts/src/EnsText.sol`, `contracts/script/ParoleTree.sol`, `crates/mandate/src/ens.rs`, `quarantine.rs`, `frontend/src/lib/live` | built, fork-tested on Sepolia and mainnet, Rust reader and watcher tested against a deployed tree on a Sepolia fork |
| **One deploy script for Sepolia and mainnet**, addresses and limits picked by chain id, small limits on mainnet | `contracts/script/DeployQuarantine.s.sol` | dry run on a mainnet fork: about 15.0M gas (forge's padded estimate; about 11.5M unpadded), 35 transactions |
| **Payments bound to the agent's key**: a `signer` record per name; the runner signs `parole:{quote}:{agent}` and the gateway checks it (always on mainnet) | `crates/mandate/src/signing.rs`, `crates/gateway/src/mandate_guard.rs` | built, tested |
| **No double spend under concurrency**: approved payments are held against every ancestor's budget until settled or released | `crates/gateway/src/ledger.rs` | built, tested |
| **`ratePerMinute` enforced** from the last 60 seconds of consensus-timestamped spend | `crates/mandate/src/guard.rs` | built, tested |
| **Fail closed**: an unreadable chain means "unavailable" (never "revoked", never paid); a failed quarantine write skips the tainted step | `guard.rs`, `autopilot.rs`, `trader.rs` | built, tested |
| **Admin token** on container stop, chaos and mock-mandate routes; required on mainnet; never shipped in the dashboard bundle | `crates/gateway/src/routes.rs`, `frontend` | built |
| **Price-checked sells**: Chainlink feed per asset, `maxLossBps`, stale-price refusal; only the input token may leave the account | `contracts/src/ParoleAccount.sol` | built, 31 unit tests, mainnet fork sell test |
| **ENSIP-26 agent records**: the deploy script writes an `agent-context` text record on each name (what the name is, which ParoleAccount it goes with (none for `root`), which limits apply), and the dashboard shows it on the Permissions tab. ENSIP-26 is a draft. No `agent-endpoint[...]` record is written, because there is no public endpoint | `contracts/script/ParoleTree.sol`, `frontend/src/pages/AgentDetail.tsx` | built, fork-tested (`testAgentContextRecordsResolve`) on Sepolia and mainnet; the dashboard read is built but not yet run against a deployed tree |
| **Registrar locked down**: only the owner or a named minter can mint, and only into the parent's real subregistry | `contracts/src/MandateRegistrar.sol` | built, tested |
| **Quarantines on HCS** (`parole.quarantine.v1`): who, why, and the Ethereum tx, published by the runner | `crates/agent/src/bin/agent_runner/taint.rs` | built, message unit-tested; not yet published live (needs a funded Hedera wallet and topic) |
| **Hedera mainnet presets**: USDC `0.0.456858`, Blocky402 mainnet facilitator, mainnet mirror, all picked from `HEDERA_NETWORK`; mock mandates refused on mainnet | `crates/gateway/src/env.rs`, `main.rs` | built |
| **Mainnet runbook** and env templates | `MAINNET.md`, `crates/*/.env.mainnet.example` | written |
| **No private keys in env**: your browser wallet is root and deploys with `--account`/`--ledger`; every other wallet (watcher, trader, per-agent signers, Hedera wallets) comes from one seed in a key file on the server, and the services refuse to start if a raw key is in their environment | `crates/mandate/src/keys.rs`, `crates/common/src/hedera_wallet.rs` | built, tested |
| **Wallets page**: one "Authorize" from root writes the `signer` records, grants the watcher role (revoking older watchers), sets the trader on the `ParoleAccount` and sends gas; Hedera wallets activate themselves once funded; the HCS topic is created from the page | `frontend/src/pages/Wallets.tsx`, `/v1/wallets`, `/v1/admin/topic` | built, end to end on a mainnet fork |
| **Testnet / Mainnet switch** in the dashboard top bar, each network with its own gateway, runner, tree and admin tokens | `frontend/src/lib/config.ts`, `Topbar.tsx` | built |
| **AI provider from the dashboard**: Claude, OpenAI, Hugging Face or any OpenAI-compatible server; the key and model are checked, saved next to the key file, swapped in live, shown masked, and only accepted behind the admin token | `crates/common/src/ai.rs`, Settings page | built, tested against mock providers |

### What changed on Hedera

The Hedera services are the same as in September: HCS, HTS (USDC), scheduled
transactions, x402 settled by Blocky402, and the mirror node. What is new is how
Parole uses them:

- **Generated wallets.** Hedera wallets come from the same seed as every other
  Parole wallet and activate themselves once funded (the account is created when
  HBAR arrives, then Parole associates it with USDC). Before, one shared key sat
  in `.env`.
- **Quarantine audit messages** on HCS (`parole.quarantine.v1`), next to the
  receipts and refusals.
- **Rate limits from consensus timestamps**: `ratePerMinute` counts spend by the
  HCS consensus time of each receipt.
- **In-flight reservations**: an approved payment holds budget at every ancestor
  until it settles or is released.
- **Mainnet presets** picked from `HEDERA_NETWORK`.

None of this has run on a live Hedera network yet. The September testnet accounts
and topic (`0.0.10492140`, `0.0.10499031`, `0.0.10494264`) were last active on
2026-09-18.

### Test results

- `forge test`: 10 registrar and 31 ParoleAccount/ParoleLedger unit tests, all passing (41 passed). The
  10 fork tests show as skipped when there is no fork.
- `forge test --match-contract ParoleTreeFork --fork-url <rpc>`: 10 of 10 on a **mainnet** fork, and 9
  passed plus 1 skipped on a Sepolia fork (the skipped one is the mainnet-only Chainlink sell test). The
  suite includes `testOwnerCanSwapTheWatcher` (root grants a new watcher and revokes the old one) and
  `testAgentContextRecordsResolve` (the ENSIP-26 records read back). Each run builds the full tree on a fork of the production ENSv2 contracts and checks the records,
  the watcher's single-key grant, the registrar refusing strangers and richer children, a real buy through
  the Uniswap API proxy and Universal Router 2.1.2 (allowance back to 0), quarantine shrinking trades on
  chain, a Chainlink-priced sell on mainnet, and one `unregister` stopping all trading.
- `cargo test --workspace`: 92 passed, 0 failed, 6 ignored. By crate: mandate 28, gateway 24 + 1, runner 15,
  agent library 11, common 10, meter 3. The 6 ignored need the network, Docker or a live chain (3 are the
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

1. **One Hedera account per agent** instead of a shared wallet, with HTS allowances from a treasury, so
   a leaked runner can't move more than one agent's allowance.
2. **Watcher as a Hedera scheduled transaction**: clear a quarantine automatically after a set time
   unless renewed, so a stuck watcher can't freeze an agent forever.
3. **Mount the tree under a real `.eth` name** so the Universal Resolver and other ENS apps can read
   mandates.
4. **Signed Uniswap quotes or a TWAP check** so sells work on chains with no Chainlink feed.
5. **Mandates for more rails**: the same `ParoleLedger` check for other DEX routers and for x402 on EVM
   chains.
