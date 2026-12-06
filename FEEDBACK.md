# Uniswap developer feedback

From building Parole's trading agent at ETHGlobal Agentic Markets (Dec 2026). The agent trades from
`ParoleAccount`, a smart-contract account that enforces the agent's spending mandate on every swap
(`contracts/src/ParoleAccount.sol`). It is built to get its calldata from the Uniswap Trading API
(`crates/agent/src/uniswap.rs`) and send the swap on Sepolia or Ethereum mainnet. So far it is
fork-tested only. The fork tests build their own calldata (`testRealBuyThroughTheApiProxy` in
`contracts/test/ParoleTreeFork.t.sol`). On 6 Dec 2026 `scripts/fork-e2e.sh` also sent real `/quote`
and `/swap` requests to the live API with a real key and executed the answers through `ParoleAccount`
on a local mainnet fork: an allowed buy, a buy refused under quarantine, a small buy still allowed,
and a Chainlink-priced sell. No swap has been made on a live chain yet.

Everything below happened while building. Items marked *(not yet verified live)* are from reading
docs and the OpenAPI spec only.

## What worked well

- **The OpenAPI spec at `https://trade-api.gateway.uniswap.org/v1/api.json`** was the most reliable
  reference. Field-level descriptions (`QuoteOutput.minimumAmount`, `permitData` being nullable,
  `swapTransaction` only for CLASSIC without an embedded permit) answered questions the guides didn't.
- **The no-Permit2 workflow (`x-permit2-disabled`)** is exactly what a contract swapper needs: a
  contract can't sign EIP-712 messages, but it can approve. Having one proxy address across chains
  made it easy to put on an allowlist (see friction item 7 for when that address changed).
- **Testnet support** (Sepolia, Unichain Sepolia, Base Sepolia) let us test against real deployed
  contracts and real liquidity on a Sepolia fork instead of mocks.
- **`protocols: ["V2","V3","V4"]`** to keep routing on AMMs is clear and documented.
- **The `x-agent-info` header** is easy to adopt from the spec: one optional JSON header on `/quote`
  and `/swap`. We send `decision_origin: autonomous`, since the model picks the trade size. It is
  sent on live `/quote` and `/swap` calls (200 OK on 6 Dec 2026). We have not yet checked the
  response for `x-agent-info-status`, so we can't tell whether it was recorded.
- **Quoting for an address with no code worked.** Our `ParoleAccount` existed only on the fork, yet
  `/quote` and `/swap` answered 200 with `txFailureReasons: []` and echoed it as `swap.from`. That let
  us run live answers through our contracts on a fork before deploying anything.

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
5. **Contract swappers and `permitData`.** Verified live: with `x-permit2-disabled: true` the API
   (6 Dec 2026, mainnet) returns `permitData: null` and a `swap.to` of the approval proxy,
   which is the path we use. Still open *(not yet verified live)*: the docs don't say whether an
   existing on-chain Permit2 allowance (Permit2 → router) makes `/quote` return `permitData: null`
   without that header. For contract accounts that's the deciding question between the Permit2 and
   proxy routes. A sentence on what counts as "already holds a valid permit" would settle it.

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

7. **The approval proxy moved, silently.** On 6 Dec 2026 `/swap` with `x-permit2-disabled: true`
   started returning `swap.to = 0x02E5be68D46DAc0B524905bfF209cf47EE6dB2a9` on mainnet instead
   of `0x0000000085E102724e78eCd2F45DC9cA239Affad`. The bytecode is identical (same keccak) and it still
   forwards to Universal Router 2.1.2, but our runner checks `swap.to` against an allowlist and our
   account contract only approves allowlisted targets, so every live trade would have been refused. We
   found it with the first real API key, before deploying. A changelog entry, or a documented list of
   valid proxy addresses, would save every integrator that allowlists the proxy from the same surprise.

Items 8 to 11 came from running live `/quote` and `/swap` answers through our account on a mainnet
fork (`scripts/fork-e2e.sh`, 6 Dec 2026, run twice; logs in [`docs/fork-e2e/`](docs/fork-e2e/)). None broke a trade. Item 12 came from building a v4 hook.

8. **`swap.data` has 22 extra bytes after the ABI-encoded call.** Every `/swap` answer we got was 22
   bytes longer than the encoded `execute(...)` call (1402 = 1380 + 22, 698 = 676 + 22). Re-encoding
   the decoded arguments reproduces everything before the tail. The tail starts with ASCII `unix`
   and changes per quote, so it looks like a tracking marker. The proxy ignores it, but anyone who
   checks calldata by decoding and re-encoding it (an account contract, an auditor) sees a mismatch.
   Documenting it would help.
9. **`swap.value` is a hex string (`"0x00"`).** Other amounts in the answer are decimal strings. Code
   that parses `value` as a decimal number fails on it. One format, or a note in the spec, would help.
10. **`swap.gasLimit` is too low when the caller is a contract.** It was 186k to 248k, which fits
    calling the proxy directly. Through our account (approve, call, reset, balance checks, ledger
    charge) the same swaps used 549k to 663k gas. A wallet that sends with the API's `gasLimit` would
    run out of gas. A note that `gasLimit` assumes an EOA caller would help; we estimate gas ourselves.
11. **With the default `hooksOptions`, trades sometimes went through a third-party hooked pool.** In
    our first run, 1 USDC and 0.40 USDC to WETH were routed through a v4 pool with someone else's hook
    and a dynamic fee (`0x800000`). In a second run an hour later, the buys took a hookless v4 pool
    and the WETH sell took that hooked pool. It worked, and the route string shows the
    hook address, which helped. A hook runs its own code and can change the fee at swap time, so an
    agent that wants plain pools should send `hooksOptions: V4_NO_HOOKS`. We found that option in the
    OpenAPI spec only after the first run; it isn't in the guides we read. Two small asks: mention it in any
    guide for agents or contract swappers, and fix the spec's description of it, which calls the
    field `hookOptions` while the property is `hooksOptions`. An option to allow only listed hooks
    would also help. Our fork tests had covered only v3 routes, so we found this only with live answers.
12. **Hooks can't see the real swapper behind the approval proxy.** We wrote a v4 hook
    (`contracts/src/ParoleHook.sol`) that asks Universal Router 2.1.2 for `msgSender()` to learn who
    is trading. When a trade comes through the approval proxy, the proxy calls the router, so
    `msgSender()` returns the proxy for every API user. Our fork test
    `testApiProxyAgentIsAnUnknownSwapperToTheHook` shows it. So a hook can check trades sent straight
    to the router, but not trades that come through the Trading API. It would help if the proxy
    exposed the original caller (for example its own `msgSender()` during `execute`), or passed it to
    the router in a form hooks can read, such as `hookData`.

## Suggestions

- A short "smart-contract swapper" guide: no-Permit2 header, proxy address, the exact-approval
  pattern, and how to check the returned `to` against an allowlist.
- Document the Universal Router input changes per version next to the router addresses.
- Return the token amount the proxy will pull (or the decoded command list) alongside `/swap`
  calldata, so an account can check it without decoding.
- Let hooks identify the original caller of the approval proxy (item 12).
- Document the `swap.data` tail, the `swap.value` format and what `swap.gasLimit` assumes
  (items 8 to 10).

The Uniswap Developer Feedback Form will link to this file.
