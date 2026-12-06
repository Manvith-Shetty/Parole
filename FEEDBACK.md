# Uniswap developer feedback

From building Parole's trading agent at ETHGlobal Agentic Markets (Dec 2026). The agent trades from
`ParoleAccount`, a smart-contract account that enforces the agent's spending mandate on every swap
(`contracts/src/ParoleAccount.sol`). It is built to get its calldata from the Uniswap Trading API
(`crates/agent/src/uniswap.rs`) and send the swap on Sepolia or Ethereum mainnet. So far it is
fork-tested only: real buys go through the Uniswap API proxy and Universal Router 2.1.2 on Sepolia
and mainnet forks. Live API calls are pending an API key, and no live swap has been made yet.

Everything below happened while building. Items marked *(not yet verified live)* are from reading
docs and the OpenAPI spec, since we don't have an API key yet.

## What worked well

- **The OpenAPI spec at `https://trade-api.gateway.uniswap.org/v1/api.json`** was the most reliable
  reference. Field-level descriptions (`QuoteOutput.minimumAmount`, `permitData` being nullable,
  `swapTransaction` only for CLASSIC without an embedded permit) answered questions the guides didn't.
- **The no-Permit2 workflow (`x-permit2-disabled`)** is exactly what a contract swapper needs: a
  contract can't sign EIP-712 messages, but it can approve. Having one proxy address across chains
  (`0x0000000085E102724e78eCd2F45DC9cA239Affad`) made it easy to put on an allowlist.
- **Testnet support** (Sepolia, Unichain Sepolia, Base Sepolia) let us test against real deployed
  contracts and real liquidity on a Sepolia fork instead of mocks.
- **`protocols: ["V2","V3","V4"]`** to keep routing on AMMs is clear and documented.
- **The `x-agent-info` header** is easy to adopt from the spec: one optional JSON header on `/quote`
  and `/swap`. We send `decision_origin: autonomous`, since the model picks the trade size. It is
  unit-tested on a locally built request only *(not yet verified live)*: we have not seen an
  `x-agent-info-status` response.

## Friction we hit

1. **The Universal Router 2.1 line changed the `V3_SWAP_EXACT_IN` input, and nothing surfaced it
   except a revert.** Encoding `(recipient, amountIn, amountOutMin, path, payerIsUser)` as we did for
   the older Sepolia router (`0x3A9D48AB9751398BbFa63ad67599Bb04e4BdF98b`, which our first Sepolia code
   used) makes 2.1.2 (`0x7E4f6c5e954Da5c61B3423D81E2277431Ac043f3`) revert with `SliceOutOfBounds()`. It works once an extra trailing `uint256[]` is
   appended. This is not specific to 2.1.2: the OpenAPI spec (`UniversalRouterVersion`) says 2.1.2 is
   a redeploy of 2.1.1 with identical calldata, so 2.1.1 takes the same input. We found this by
   trial on a fork (now covered by `contracts/test/ParoleTreeFork.t.sol`, `testRealBuyThroughTheApiProxy`). A
   line in the supported-chains or Universal Router docs ("2.1.x adds a field to V2/V3 swap inputs")
   would have saved an hour. A decoded error name in the API's simulation errors would also help.
2. **The approval proxy's `execute` arguments aren't documented.** We read the selector from bytecode
   (`execute(address,address,uint256,bytes,bytes[],uint256)`) and found from a failing trace that the
   first address is the router and the second is the token. With the order reversed it reverts
   `TRANSFER_FROM_FAILED` from inside the router, which points in the wrong direction. This only matters
   for people building or checking the calldata themselves (auditors, account contracts), but it's
   exactly what a security-minded integrator does.
3. **The no-Permit2 flow defaults to a standing unlimited approval.** The docs say so honestly
   ("Traditional ERC-20 approvals … grant persistent unlimited token allowances"). For agents this
   is the risky part: an agent's key or code going wrong shouldn't leave an unlimited allowance behind.
   `ParoleAccount` approves exactly the trade's amount, makes the one call, and sets the approval back
   to 0 in the same transaction (`ParoleAccount.sol`; fork test
   `testRealBuyThroughTheApiProxy` checks the allowance is 0 after, on both Sepolia and mainnet forks). It would help if the API could
   say this pattern is supported, or return the exact amount the proxy will pull next to the calldata.
4. **Two documentation URLs didn't work for us:** `https://api-docs.uniswap.org/` failed DNS
   resolution, and the API reference pages (`/docs/api-reference/aggregator_quote`,
   `create_swap_transaction`, `check_approval`) returned 404 on the Markdown (`llms.mdx`) path that the
   other docs pages redirect to. Tools and agents that read docs as Markdown hit this.
5. **Contract swappers and `permitData`** *(not yet verified live)*: the docs don't say whether an
   existing on-chain Permit2 allowance (Permit2 → router) makes `/quote` return `permitData: null`.
   For contract accounts that's the deciding question between the Permit2 and proxy routes. A sentence
   on what counts as "already holds a valid permit" would settle it.

6. **Sells need a price the API doesn't give the contract.** A contract account that limits
   spending in dollars has to value the token it sells. The quote has the price, but the contract
   can't trust calldata from an off-chain service, so `ParoleAccount` reads a Chainlink feed and
   refuses sells with no feed. On Sepolia this breaks down: Chainlink's ETH/USD feed is live there,
   but the Sepolia USDC/WETH 0.05% pool our fork test routes through trades about 97% away from it (on a
   fork, 1 USDC bought WETH worth about $0.027 at the oracle price), so every swap fails a 3% loss
   check. We leave the feed unset on Sepolia, which means sells only work on mainnet. A signed quote
   (the API signs `amountIn`, `amountOut`, expiry) would let contracts check the price without an
   oracle, and a note in the testnet docs that testnet pool prices aren't market prices would save
   others the same surprise.

## Suggestions

- A short "smart-contract swapper" guide: no-Permit2 header, proxy address, the exact-approval
  pattern, and how to check the returned `to` against an allowlist.
- Document the Universal Router input changes per version next to the router addresses.
- Return the token amount the proxy will pull (or the decoded command list) alongside `/swap`
  calldata, so an account can check it without decoding.

The Uniswap Developer Feedback Form will link to this file.
