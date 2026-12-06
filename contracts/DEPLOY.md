# Deploying the Parole contracts

One script, `script/DeployQuarantine.s.sol`, deploys the whole thing on
Sepolia (chain 11155111) or Ethereum mainnet (chain 1). It picks addresses and
limits from the chain id (`script/ParoleTree.sol`, `_net` and `_policy`).

What one broadcast creates, on the production ENSv2 contracts:

- three `UserRegistry` proxies (top, under `root`, under `agent.root`) and one
  `PermissionedResolver` per name, with all 14 text records seeded at creation
  (the mandate keys, `description` and an ENSIP-26 `agent-context` record)
- `MandateRegistrar`, which mints `agent.root` and `sub.agent.root` and refuses
  any child that would hold more than its parent
- a watcher grant on each resolver for the `quarantined` key only
- `ParoleLedger`, which walks the tree on chain and charges every ancestor
- two `ParoleAccount`s (trader on `sub.agent.root`, fixer on `agent.root`) with
  the Uniswap Trading API proxy (exact direct approval) and Universal Router
  2.1.2 (through Permit2; on Sepolia also the older router) allowlisted,
  WETH allowlisted, and on mainnet the Chainlink ETH/USD feed for sells

## 1. Build and test (no keys)

```sh
cd contracts
forge build
forge test
forge test --match-contract ParoleTreeFork --fork-url https://ethereum-sepolia-rpc.publicnode.com
forge test --match-contract ParoleTreeFork --fork-url https://ethereum-rpc.publicnode.com
forge test --match-contract ParoleHookFork --fork-url https://ethereum-rpc.publicnode.com
```

Plain `forge test` runs the unit tests (62 passed in the last run: 10
registrar, 31 ParoleAccount, 21 ParoleHook) and reports the 25 fork tests as
skipped. The fork suites need `--fork-url`. `ParoleTreeFork` builds a full tree
on a fork of the ENSv2 deployment and makes a real swap through the Uniswap API
proxy on a fork of each network. Last run: 10 of 10 on a mainnet fork, and 9
passed plus 1 skipped on a Sepolia fork (the mainnet-only Chainlink sell
test). `ParoleHookFork` runs the v4 hook against the real PoolManager and
Universal Router 2.1.2; it only runs on mainnet. Last run: 15 of 15 on a
mainnet fork.

Nothing from this event has been deployed on a live network yet. The steps
below are how to do it.

## 2. Simulate, then deploy

```sh
cast wallet import root --interactive
export TREE_VERSION=parole-v2

forge script script/DeployQuarantine.s.sol --rpc-url "$ETH_RPC_URL" --account root
forge script script/DeployQuarantine.s.sol --rpc-url "$ETH_RPC_URL" --account root --broadcast --slow
```

No private key goes in an env var: `--account` reads Foundry's encrypted
keystore, and `--ledger` signs on a hardware wallet. The deploying account owns
the tree, so use the same wallet you connect in the dashboard.

The first command is a dry run that prints the addresses and the gas estimate.
On a mainnet fork the dry run is 35 transactions and about 15.0M gas. That is
forge's padded estimate; the unpadded figure is about 11.5M. At 6 gwei that is
about 0.09 ETH padded, or about 0.07 ETH unpadded. Check the gas price on the
day, since the ETH cost moves with it. Sepolia costs almost nothing.

The watcher, trader and fixer default to the deploying account and the
`signer` records start empty. After the runner starts, the dashboard's Wallets
page swaps them for the wallets Parole generated in its key file, in one
"Authorize": the `signer` record on each name, the watcher role on each
resolver (older watchers are revoked), and the trader on the `ParoleAccount`.
`WATCHER_ADDRESS`, `TRADER_ADDRESS`, `FIXER_ADDRESS`, `ROOT_SIGNER`,
`AGENT_SIGNER` and `SUB_SIGNER` still override them at deploy time. Change
`TREE_VERSION` to deploy a second tree from the same account.

The script prints:

```
Deployed from block                   -> VITE_ENS_FROM_BLOCK
TopRegistry (holds root)              -> MANDATE_REGISTRY_ADDRESS, VITE_ENS_TOP_REGISTRY
MandateRegistrar                      -> VITE_ENS_REGISTRAR
ParoleLedger                           -> PAROLE_LEDGER
ParoleAccount sub.agent.root (trader)  -> PAROLE_ACCOUNT
```

and the registries, resolvers and fixer account. If a broadcast stops partway,
rerun it with `--resume`.

## 3. Check it from the outside

```sh
cast call $TOP 'getSubregistry(string)(address)' root --rpc-url $ETH_RPC_URL
cast call $LEDGER 'check(address,uint256,address,address)(uint8,string,string)' \
  $ACCOUNT 1000000 $USDC $WETH --rpc-url $ETH_RPC_URL
```

A `0` first value means the trade would pass the mandate.

```sh
PAROLE_RPC_URL=$ETH_RPC_URL PAROLE_TOP_REGISTRY=$TOP PAROLE_LEAF=sub.agent.root \
  cargo test -p mandate --test live_sepolia -- --ignored --nocapture --test-threads=1
```

Add `PAROLE_KEY_FILE` (the runner's key file) to also check the `signer` records
against it and to quarantine and clear the leaf for real with the generated
watcher (two transactions). Run with `--test-threads=1` so the two tests don't
race on the leaf.

## 4. Optional: the Uniswap v4 hook

`script/DeployHook.s.sol` mines a hook address with the right flag bits,
deploys `ParoleHook` through the CREATE2 deployer, and with `INIT_POOL=true`
registers, creates and (with `SEED_USDC`) seeds a USDC/WETH pool.
`script/HookDemo.s.sol` then runs fund, swap, quarantine, refused and clear
against it. Both need `--sender`. Steps and amounts are in
[MAINNET.md section 9](../MAINNET.md#9-optional-the-uniswap-v4-hook). They have
run only on local forks.

## 5. Revoke

`cast send $TOP 'unregister(uint256)' $(cast keccak root) --account root`
takes the whole tree dark: the gateway refuses every payment and the ledger
refuses every swap, both naming `root` as the blocker.
