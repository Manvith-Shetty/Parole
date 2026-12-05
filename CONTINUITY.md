# What's new in Leash for Agentic Markets

Leash was first built in September 2026 (last commit before this event:
[`c7e14ca`](https://github.com/Manvith-Shetty/Leash/commit/c7e14ca)). Everything
listed under "New" was built during ETHGlobal Agentic Markets (3 to 10 Dec 2026),
on the `agentic-markets` branch. The full diff is
`git diff c7e14ca..agentic-markets`.

## In one sentence

September's Leash made an agent ask a gateway before it paid. The new Leash takes
an agent's power to pay **and to trade** away the moment it reads something it
shouldn't trust, and the check now runs where the money actually moves: in the
agent's own trading account on Sepolia and in every payment check on Hedera.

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
| **Quarantine** as an on-chain record: `quarantined` on any name blocks spending and trading at that name and everything under it, with the reason (where the untrusted text came from) kept | `crates/mandate/src/guard.rs`, `contracts/src/LeashLedger.sol` | built, tested |
| **Watcher key** that can write only `quarantined` (ENSv2 Enhanced Access Control); it can freeze and clear an agent but can't raise any limit | `contracts/script/DeployQuarantine.s.sol`, `crates/mandate/src/quarantine.rs` | built, fork-tested |
| **LeashAccount**: the agent's trading account holds the funds; the agent's key can only call `swap`, and each swap is checked on its *results* (balance changes), so any Uniswap route works | `contracts/src/LeashAccount.sol` | built, tested on a Sepolia fork against the real Universal Router |
| **LeashLedger**: swap spending charged against every ancestor's `swapBudget` / `swapMaxPerCall`, with tokens limited to `allowedAssets`, read live from the ENS tree | `contracts/src/LeashLedger.sol` | built, tested |
| Mock-mode quarantine endpoint for local demos | `POST /v1/mandate/quarantine` | built |
| **Quarantine shrinks instead of freezing**: while quarantined, only `quarantineAllows` services up to `quarantineMaxPerCall` pass (agents may still pay to think; repairs and big trades are refused) | `LeashLedger.sol`, `crates/mandate/src/guard.rs` | built, tested on both rails |
| **Taint follows the data in Autopilot**: log lines are untrusted, so the diagnoser is quarantined before reading them; a plan written from them quarantines the repair agent, whose repair is then refused; a clean diagnosis from structured health alone decides what's bought, and what the tainted plan wanted extra is recorded as dropped | `crates/agent/src/bin/agent_runner/autopilot.rs`, `taint.rs` | built, unit-tested |
| **A realistic injection path**: the demo API logs unknown routes (decoded), so anyone can write into the logs with one request; `poison-logs` chaos does exactly that, then kills the cache | `demo/shop/api.py`, `crates/gateway/src/ops.rs` | built |
| **Uniswap Trading API client** for contract swappers (`x-permit2-disabled`, AMM routes, Uniswap's own `minimumAmount` as the account's floor) | `crates/agent/src/uniswap.rs` | built, unit-tested; live calls pending an API key |
| **LeashAccount target allowlist**: Universal Routers via one-block Permit2, the Uniswap API proxy via an exact approval reset to 0 in the same transaction | `contracts/src/LeashAccount.sol` | built, fork-tested through the real proxy and Universal Router 2.1.2 |
| **Trading agent**: Uniswap quotes as trusted market data, news as untrusted text (quarantine first), a decision bought over x402 on Hedera, the trade sent from its LeashAccount on Sepolia (refusals are mined so they're visible), then a clean prices-only decision | `crates/agent/src/bin/agent_runner/trader.rs`, `POST /v1/trade` | built, unit-tested; live run pending keys |

### Test results so far

- `forge test`: 24 unit tests for LeashAccount/LeashLedger, all passing (including quarantine shrinking,
  the proxy's exact approval, unknown targets refused, only the owner sets targets).
- `forge test --fork-url $SEPOLIA_RPC_URL --match-contract LeashForkTest`: 8 tests against real Sepolia
  contracts (ENSv2 factory, Circle USDC, Permit2, Universal Router 2.0 and 2.1.2, the Uniswap API proxy,
  the 0.05% USDC/WETH pool), all passing: real swaps through the router and through the API proxy,
  over-limit refusal, watcher quarantine and clear, watcher can't raise the budget, revoking `root`, expiry.
- `cargo test --workspace`: mandate 22, gateway 20, runner 13, agent library 9, all passing.
- `script/DeployQuarantine.s.sol` simulated on a Sepolia fork: about 12M gas.
- `cargo test -p mandate -p gateway`: 21 + 20 passing, including the new quarantine checks (a quarantined
  leaf is refused with its reason kept, a quarantined ancestor blocks every child and is named first, clearing
  with `0` restores spending, expiry outranks quarantine) and the watcher's name hashing and key parsing.
- The September tests still pass (8 registrar tests + the fork test).

## Roadmap after the hackathon

To be filled in as the remaining pieces land.
