# Deploying the Leash contracts

One script, `script/DeployQuarantine.s.sol`, deploys the whole thing on
Sepolia (chain 11155111) or Ethereum mainnet (chain 1). It picks addresses and
limits from the chain id (`script/LeashTree.sol`, `_net` and `_policy`).

What one broadcast creates, on the production ENSv2 contracts:

- three `UserRegistry` proxies (top, under `root`, under `agent.root`) and one
  `PermissionedResolver` per name, with every text record seeded at creation
- `MandateRegistrar`, which mints `agent.root` and `sub.agent.root` and refuses
  any child that would hold more than its parent
- a watcher grant on each resolver for the `quarantined` key only
- `LeashLedger`, which walks the tree on chain and charges every ancestor
- two `LeashAccount`s (trader on `sub.agent.root`, fixer on `agent.root`) with
  the Uniswap Trading API proxy, Universal Router 2.1.2 and Permit2 allowlisted,
  WETH allowlisted, and on mainnet the Chainlink ETH/USD feed for sells

## 1. Build and test (no keys)

```sh
cd contracts
forge build
forge test
forge test --match-contract LeashTreeFork --fork-url https://ethereum-sepolia-rpc.publicnode.com
forge test --match-contract LeashTreeFork --fork-url https://ethereum-rpc.publicnode.com
```

The fork suite builds a full tree on the live ENSv2 deployment and makes a real
swap through the Uniswap API proxy on each network.

## 2. Simulate, then deploy

```sh
export DEPLOYER_KEY=0x...
export WATCHER_ADDRESS=0x...
export TRADER_ADDRESS=0x...
export FIXER_ADDRESS=0x...
export SUB_SIGNER=0x...
export AGENT_SIGNER=0x...
export TREE_VERSION=leash-v2

forge script script/DeployQuarantine.s.sol --rpc-url "$ETH_RPC_URL"
forge script script/DeployQuarantine.s.sol --rpc-url "$ETH_RPC_URL" --broadcast --slow
```

The first command is a dry run that prints the addresses and the gas estimate.
Mainnet costs about 13.6M gas, around 0.08 ETH at 6 gwei. Sepolia costs almost
nothing.

`ROOT_SIGNER`, `AGENT_SIGNER` and `SUB_SIGNER` set the `signer` text record on
each name. The gateway then only accepts a payment for that name when the
runner signs it with the matching key (`AGENT_KEYS`). Change `TREE_VERSION` to
deploy a second tree from the same deployer.

The script prints:

```
Deployed from block                   -> VITE_ENS_FROM_BLOCK
TopRegistry (holds root)              -> MANDATE_REGISTRY_ADDRESS, VITE_ENS_TOP_REGISTRY
MandateRegistrar                      -> VITE_ENS_REGISTRAR
LeashLedger                           -> LEASH_LEDGER
LeashAccount sub.agent.root (trader)  -> LEASH_ACCOUNT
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
LEASH_RPC_URL=$ETH_RPC_URL LEASH_TOP_REGISTRY=$TOP LEASH_LEAF=sub.agent.root \
  cargo test -p mandate --test live_sepolia -- --ignored --nocapture
```

Add `LEASH_WATCHER_KEY` to also quarantine and clear the leaf for real (this
sends two transactions from the watcher).

## 4. Revoke

`cast send $TOP 'unregister(uint256)' $(cast keccak root) --private-key $DEPLOYER_KEY`
takes the whole tree dark: the gateway refuses every payment and the ledger
refuses every swap, both naming `root` as the blocker.
