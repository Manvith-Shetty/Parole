#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export PATH="$ROOT/.cache/foundry:$PATH"
WORK="$ROOT/.cache/fork-e2e"
mkdir -p "$WORK"
rm -f "$WORK"/*.json "$WORK"/*.txt

FORK_URL="${FORK_URL:-https://ethereum-rpc.publicnode.com}"
PORT="${PORT:-8547}"
RPC="http://127.0.0.1:$PORT"
API="${UNISWAP_API_URL:-https://trade-api.gateway.uniswap.org/v1}"
AGENT_INFO='{"decision_origin":"autonomous","integration_name":"parole","version":"0.1.0"}'
OUT_DIR="../.cache/out-fork-e2e"
CACHE_DIR="../.cache/cache-fork-e2e"

USDC=0xa0b86991c6218b36c1d19d4a2e9eb0ce3606eb48
WETH=0xc02aaa39b223fe8d0a0e5c4f27ead9083c756cc2
PROXY=0x02e5be68d46dac0b524905bff209cf47ee6db2a9
ROUTER=0x23617e59a5925b2a4bf75d73ff6711cd0b29de85
DEPLOYER=0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266
WHALES="0x55fe002aeff02f77364de339a1292923a15844b8 0x37305b1cd40574e4c5ce33f8e8306be057fd7341 0x28c6c06298d514db089934071355e5743bf21d60"
SUB_DNS=0x03737562056167656e7404726f6f7400
REASONS=(Ok NameMissing Expired Quarantined ServiceNotAllowed AssetNotAllowed BadRecord OverMaxPerCall OverBudget)
REFUSED_SIG="Refused(uint8,string,string)"
SWAP_SIG="swap(address,address,address,uint256,uint256,bytes)"
EXECUTE_SIG="execute(address,address,uint256,bytes,bytes[],uint256)"

UNISWAP_KEY="$(grep -m1 '^UNISWAP_API_KEY=' "$ROOT/crates/agent/.env" 2>/dev/null | cut -d= -f2- | tr -d '\r"'"'"' ' || true)"
[ -n "$UNISWAP_KEY" ] || { echo "UNISWAP_API_KEY missing in crates/agent/.env"; exit 1; }

unset WATCHER_ADDRESS TRADER_ADDRESS FIXER_ADDRESS ROOT_SIGNER AGENT_SIGNER SUB_SIGNER TREE_VERSION

say() { printf '\n== %s\n' "$*"; }
kv() { printf '  %-34s %s\n' "$1" "$2"; }
lower() { tr 'A-F' 'a-f' <<<"$1"; }
num() { awk '{print $1}' <<<"$1"; }
fail() { echo "FAIL: $*"; exit 1; }

ANVIL_PID=""
cleanup() {
  if [ -n "$ANVIL_PID" ]; then
    kill "$ANVIL_PID" 2>/dev/null || true
    wait "$ANVIL_PID" 2>/dev/null || true
  fi
}
trap cleanup EXIT

say "build"
(cd "$ROOT/contracts" && forge build --out "$OUT_DIR" --cache-path "$CACHE_DIR" >/dev/null 2>&1)
kv "forge build" ok

say "anvil fork"
if cast block-number --rpc-url "$RPC" >/dev/null 2>&1; then fail "something already answers on $RPC, set PORT to a free port"; fi
anvil --fork-url "$FORK_URL" --chain-id 1 --port "$PORT" --silent >"$WORK/anvil.txt" 2>&1 &
ANVIL_PID=$!
for _ in $(seq 1 90); do
  cast block-number --rpc-url "$RPC" >/dev/null 2>&1 && break
  sleep 1
done
kill -0 "$ANVIL_PID" 2>/dev/null || fail "anvil exited, see $WORK/anvil.txt"
FORK_BLOCK="$(cast block-number --rpc-url "$RPC")"
kv "fork block" "$FORK_BLOCK"
if [ "$(cast code "$DEPLOYER" --rpc-url "$RPC")" != "0x" ]; then
  cast rpc anvil_setCode "$DEPLOYER" 0x --rpc-url "$RPC" >/dev/null
  kv "deployer code" "cleared (mainnet 7702 delegation)"
fi
cast rpc anvil_setBalance "$DEPLOYER" 0x56bc75e2d63100000 --rpc-url "$RPC" >/dev/null

say "deploy tree (DeployQuarantine.s.sol, unlocked $DEPLOYER)"
(cd "$ROOT/contracts" && FOUNDRY_BROADCAST="../.cache/broadcast-fork-e2e" forge script script/DeployQuarantine.s.sol \
  --rpc-url "$RPC" --unlocked --sender "$DEPLOYER" --broadcast \
  --out "$OUT_DIR" --cache-path "$CACHE_DIR" >"$WORK/deploy.txt" 2>&1) || { tail -40 "$WORK/deploy.txt"; exit 1; }
pick() { grep -m1 "$1" "$WORK/deploy.txt" | grep -o '0x[0-9a-fA-F]\{40\}' | tail -1; }
TOP="$(pick 'TopRegistry')"
LEDGER="$(pick 'ParoleLedger 0x')"
ACCOUNT="$(lower "$(pick '(trader)')")"
PRINTED_SUB_RESOLVER="$(pick 'Resolver sub.agent.root')"
kv "TopRegistry" "$TOP"
kv "ParoleLedger" "$LEDGER"
kv "trader ParoleAccount" "$ACCOUNT"
kv "account agent" "$(cast call "$ACCOUNT" 'agent()(address)' --rpc-url "$RPC")"
kv "proxy target mode (2=Direct)" "$(cast call "$ACCOUNT" 'targets(address)(uint8)' "$PROXY" --rpc-url "$RPC")"
kv "WETH asset (allowed,dec,feed)" "$(cast call "$ACCOUNT" 'assets(address)(bool,uint8,address)' "$WETH" --rpc-url "$RPC" | tr '\n' ' ')"

ROOT_NODE="$(cast keccak "$(cast abi-encode 'f(bytes32,bytes32)' 0x0000000000000000000000000000000000000000000000000000000000000000 "$(cast keccak root)")")"
AGENT_NODE="$(cast keccak "$(cast abi-encode 'f(bytes32,bytes32)' "$ROOT_NODE" "$(cast keccak agent)")")"
SUB_NODE="$(cast keccak "$(cast abi-encode 'f(bytes32,bytes32)' "$AGENT_NODE" "$(cast keccak sub)")")"
spent() { num "$(cast call "$LEDGER" 'spent(bytes32)(uint256)' "$1" --rpc-url "$RPC")"; }
spent_all() { echo "root=$(spent "$ROOT_NODE") agent=$(spent "$AGENT_NODE") sub=$(spent "$SUB_NODE")"; }
bal() { num "$(cast call "$1" 'balanceOf(address)(uint256)' "$ACCOUNT" --rpc-url "$RPC")"; }
allowance() { num "$(cast call "$1" 'allowance(address,address)(uint256)' "$ACCOUNT" "$PROXY" --rpc-url "$RPC")"; }
check() {
  local out reason
  out="$(cast call "$LEDGER" 'check(address,uint256,address,address)(uint8,string,string)' "$ACCOUNT" "$1" "$2" "$3" --rpc-url "$RPC" | tr '\n' ' ')"
  reason="$(awk '{print $1}' <<<"$out")"
  echo "${REASONS[$reason]} ($out)"
}

say "fund trader account with 5 USDC from a whale"
WHALE=""
for w in $WHALES; do
  b="$(num "$(cast call "$USDC" 'balanceOf(address)(uint256)' "$w" --rpc-url "$RPC")")"
  [ "$(cast call "$USDC" 'isBlacklisted(address)(bool)' "$w" --rpc-url "$RPC")" = "false" ] || continue
  if [ "$(node -e 'console.log(BigInt(process.argv[1]) >= 5000000n)' "$b")" = "true" ]; then WHALE="$w"; break; fi
done
[ -n "$WHALE" ] || { echo "no USDC whale found"; exit 1; }
cast rpc anvil_impersonateAccount "$WHALE" --rpc-url "$RPC" >/dev/null
cast rpc anvil_setBalance "$WHALE" 0xde0b6b3a7640000 --rpc-url "$RPC" >/dev/null
FUND_TX="$(cast send --async --unlocked --from "$WHALE" "$USDC" 'transfer(address,uint256)' "$ACCOUNT" 5000000 --rpc-url "$RPC")"
cast rpc anvil_stopImpersonatingAccount "$WHALE" --rpc-url "$RPC" >/dev/null
kv "whale" "$WHALE"
kv "fund tx" "$FUND_TX status=$(cast receipt "$FUND_TX" status --rpc-url "$RPC")"
[ "$(num "$(cast receipt "$FUND_TX" status --rpc-url "$RPC")")" = 1 ] || fail "fund tx reverted"
kv "account USDC" "$(bal "$USDC")"

uniswap() {
  local path="$1" body="$2" out="$3" code
  code="$(printf 'x-api-key: %s\n' "$UNISWAP_KEY" | curl -sS -X POST "$API/$path" -H @- \
    -H 'x-permit2-disabled: true' -H 'x-universal-router-version: 2.1.2' \
    -H "x-agent-info: $AGENT_INFO" -H 'accept: application/json' -H 'content-type: application/json' \
    --data-binary @"$body" -o "$out" -w '%{http_code}')"
  if [ "$code" != "200" ]; then
    echo "  Uniswap /$path answered $code: $(head -c 600 "$out")"
    return 1
  fi
}

quote_and_swap() {
  local tag="$1" tin="$2" tout="$3" amount="$4"
  node -e '
    const [f, tin, tout, amt, sw] = process.argv.slice(1);
    require("fs").writeFileSync(f, JSON.stringify({
      type: "EXACT_INPUT", amount: amt, tokenInChainId: 1, tokenOutChainId: 1,
      tokenIn: tin, tokenOut: tout, swapper: sw, slippageTolerance: 0.5,
      routingPreference: "BEST_PRICE", protocols: ["V2", "V3", "V4"]
    }));' "$WORK/$tag-quote-req.json" "$tin" "$tout" "$amount" "$ACCOUNT"
  uniswap quote "$WORK/$tag-quote-req.json" "$WORK/$tag-quote.json" || return 1
  node -e '
    const fs = require("fs");
    const [qf, sf, vf] = process.argv.slice(1);
    const b = JSON.parse(fs.readFileSync(qf, "utf8"));
    if (b.routing !== "CLASSIC") { console.error("routing " + b.routing); process.exit(1); }
    if (b.permitData != null) { console.error("permitData present"); process.exit(1); }
    const q = b.quote;
    const hasMin = q.output && q.output.minimumAmount != null;
    let min = hasMin ? BigInt(q.output.minimumAmount) : (BigInt(q.output.amount) * BigInt(10000 - Math.round(q.slippage * 100))) / 10000n;
    fs.writeFileSync(sf, JSON.stringify({ quote: q, refreshGasPrice: true }));
    const v = {
      requestId: b.requestId, routing: b.routing, amountIn: q.input.amount, amountOut: q.output.amount,
      minOut: min.toString(), minimumAmountField: hasMin, recipient: q.output.recipient, slippage: q.slippage,
      route: q.routeString, gasUseEstimate: q.gasUseEstimate, txFailureReasons: q.txFailureReasons || null,
      blockNumber: q.blockNumber
    };
    fs.writeFileSync(vf, Object.entries(v).map(([k, x]) => k + "=" + (typeof x === "object" ? JSON.stringify(x) : x)).join("\n") + "\n");
  ' "$WORK/$tag-quote.json" "$WORK/$tag-swap-req.json" "$WORK/$tag-quote.txt" || return 1
  while IFS= read -r line; do kv "quote.${line%%=*}" "${line#*=}"; done <"$WORK/$tag-quote.txt"
  uniswap swap "$WORK/$tag-swap-req.json" "$WORK/$tag-swap.json" || return 1
  node -e '
    const fs = require("fs");
    const [sf, of] = process.argv.slice(1);
    const b = JSON.parse(fs.readFileSync(sf, "utf8"));
    const s = b.swap || {};
    if (!s.to || !s.data || s.data.length <= 2) { console.error("bad swap answer"); process.exit(1); }
    fs.writeFileSync(of, [s.to, s.data, String(s.value), String(s.gasLimit), String(s.from), String(b.requestId)].join("\n") + "\n");
  ' "$WORK/$tag-swap.json" "$WORK/$tag-swap.txt" || return 1
  { read -r SWAP_TO; read -r SWAP_DATA; read -r SWAP_VALUE; read -r SWAP_GAS; read -r SWAP_FROM; read -r SWAP_REQ; } <"$WORK/$tag-swap.txt"
  AMOUNT_IN="$(grep '^amountIn=' "$WORK/$tag-quote.txt" | cut -d= -f2)"
  MIN_OUT="$(grep '^minOut=' "$WORK/$tag-quote.txt" | cut -d= -f2)"
  kv "swap.to" "$SWAP_TO"
  kv "swap.to == approval proxy" "$([ "$(lower "$SWAP_TO")" = "$PROXY" ] && echo yes || echo NO)"
  [ "$(lower "$SWAP_TO")" = "$PROXY" ] || fail "swap.to is not the approval proxy"
  kv "swap.from" "$SWAP_FROM"
  kv "swap.value" "$SWAP_VALUE"
  kv "swap.gasLimit" "$SWAP_GAS"
  kv "swap.data bytes" "$(( (${#SWAP_DATA} - 2) / 2 ))"
  kv "swap.data selector" "${SWAP_DATA:0:10} (execute sig $(cast sig "$EXECUTE_SIG"))"
  cast calldata-decode --json "$EXECUTE_SIG" "$SWAP_DATA" >"$WORK/$tag-decoded.json"
  node -e '
    const fs = require("fs");
    const [f, of] = process.argv.slice(1);
    const d = JSON.parse(fs.readFileSync(f, "utf8"));
    fs.writeFileSync(of, [d[0], d[1], String(d[2]), d[3], String(d[5]), ...d[4]].join("\n") + "\n");
  ' "$WORK/$tag-decoded.json" "$WORK/$tag-decoded.txt"
  local router token pamount commands deadline
  { read -r router; read -r token; read -r pamount; read -r commands; read -r deadline; } <"$WORK/$tag-decoded.txt"
  kv "execute.router" "$router ($([ "$(lower "$router")" = "$ROUTER" ] && echo 'UR 2.1.2, expected' || echo UNEXPECTED))"
  kv "execute.token" "$token ($([ "$(lower "$token")" = "$tin" ] && echo 'tokenIn' || echo MISMATCH))"
  kv "execute.amount" "$pamount ($([ "$pamount" = "$AMOUNT_IN" ] && echo '== quote amountIn' || echo MISMATCH))"
  kv "execute.commands" "$commands"
  [ "$(lower "$router")" = "$ROUTER" ] || fail "execute.router is not UR 2.1.2"
  [ "$(lower "$token")" = "$tin" ] || fail "execute.token is not tokenIn"
  [ "$pamount" = "$AMOUNT_IN" ] || fail "execute.amount differs from the quote amountIn"
  kv "execute.deadline" "$deadline (fork now $(cast block latest -f timestamp --rpc-url "$RPC"))"
  local i=0 cmd input dec
  tail -n +6 "$WORK/$tag-decoded.txt" | while IFS= read -r input; do
    cmd="${commands:$((2 + i * 2)):2}"
    case "$cmd" in
      00|01|08|09)
        dec="$(cast abi-decode 'f()(address,uint256,uint256,bytes,bool,uint256[])' "$input" 2>/dev/null || cast abi-decode 'f()(address,uint256,uint256,bytes,bool)' "$input" 2>/dev/null || echo undecoded)"
        kv "input[$i] cmd 0x$cmd recipient" "$(head -1 <<<"$dec")"
        kv "input[$i] amountIn,amountOutMin" "$(sed -n 2,3p <<<"$dec" | awk '{print $1}' | tr '\n' ' ')"
        kv "input[$i] path" "$(sed -n 4p <<<"$dec")"
        ;;
      04|06)
        dec="$(cast abi-decode 'f()(address,address,uint256)' "$input" 2>/dev/null || echo undecoded)"
        kv "input[$i] cmd 0x$cmd token,recipient,x" "$(awk '{print $1}' <<<"$dec" | tr '\n' ' ')"
        ;;
      0c|0b)
        dec="$(cast abi-decode 'f()(address,uint256)' "$input" 2>/dev/null || echo undecoded)"
        kv "input[$i] cmd 0x$cmd recipient,amount" "$(awk '{print $1}' <<<"$dec" | tr '\n' ' ')"
        ;;
      10)
        cast abi-decode --json 'f()(bytes,bytes[])' "$input" >"$WORK/$tag-v4.json"
        node -e '
          const d = JSON.parse(require("fs").readFileSync(process.argv[1], "utf8"));
          console.log(d[0]);
          d[1].forEach(p => console.log(p));
        ' "$WORK/$tag-v4.json" >"$WORK/$tag-v4.txt"
        local actions j=0 param
        actions="$(head -1 "$WORK/$tag-v4.txt")"
        kv "input[$i] cmd 0x10 V4 actions" "$actions"
        while IFS= read -r param; do
          case "${actions:$((2 + j * 2)):2}" in
            06) kv "  v4[$j] SWAP_EXACT_IN_SINGLE key" "$(cast abi-decode 'f()((address,address,uint24,int24,address),bool,uint128,uint128,uint256,bytes)' "$param" 2>/dev/null | head -2 | tr '\n' ' ' || echo undecoded)" ;;
            07) kv "  v4[$j] SWAP_EXACT_IN" "$(( ${#param} / 2 )) bytes" ;;
            0c) kv "  v4[$j] SETTLE_ALL currency,max" "$(cast abi-decode 'f()(address,uint256)' "$param" | awk '{print $1}' | tr '\n' ' ')" ;;
            0f) kv "  v4[$j] TAKE_ALL currency,min" "$(cast abi-decode 'f()(address,uint256)' "$param" | awk '{print $1}' | tr '\n' ' ')" ;;
            0e) kv "  v4[$j] TAKE currency,recipient,amt" "$(cast abi-decode 'f()(address,address,uint256)' "$param" | awk '{print $1}' | tr '\n' ' ')" ;;
            *) kv "  v4[$j] action 0x${actions:$((2 + j * 2)):2}" "$(( ${#param} / 2 )) bytes" ;;
          esac
          j=$((j + 1))
        done < <(tail -n +2 "$WORK/$tag-v4.txt")
        ;;
      *)
        kv "input[$i] cmd 0x$cmd" "${#input} hex chars"
        ;;
    esac
    i=$((i + 1))
  done
}

send_swap() {
  local want="$1" tin="$2" tout="$3" gas="${4:-}" tx status
  if [ -n "$gas" ]; then
    tx="$(cast send --async --unlocked --from "$DEPLOYER" --gas-limit "$gas" "$ACCOUNT" "$SWAP_SIG" "$SWAP_TO" "$tin" "$tout" "$AMOUNT_IN" "$MIN_OUT" "$SWAP_DATA" --rpc-url "$RPC")"
  else
    tx="$(cast send --async --unlocked --from "$DEPLOYER" "$ACCOUNT" "$SWAP_SIG" "$SWAP_TO" "$tin" "$tout" "$AMOUNT_IN" "$MIN_OUT" "$SWAP_DATA" --rpc-url "$RPC")"
  fi
  status="$(num "$(cast receipt "$tx" status --rpc-url "$RPC")")"
  kv "tx" "$tx"
  kv "status / gasUsed" "$status / $(cast receipt "$tx" gasUsed --rpc-url "$RPC")"
  [ "$status" = "$want" ] || fail "swap tx status $status, expected $want"
  LAST_TX="$tx"
}

simulate() {
  local tin="$1" tout="$2" out rc=0
  out="$(cast call --from "$DEPLOYER" "$ACCOUNT" "$SWAP_SIG" "$SWAP_TO" "$tin" "$tout" "$AMOUNT_IN" "$MIN_OUT" "$SWAP_DATA" --rpc-url "$RPC" 2>&1)" || rc=$?
  if [ "$rc" = 0 ]; then
    SIM_OK=1
    kv "eth_call" "ok, returns $(cast abi-decode 'f()(uint256)' "$out" 2>/dev/null || echo "$out")"
    kv "eth_estimateGas" "$(cast estimate --from "$DEPLOYER" "$ACCOUNT" "$SWAP_SIG" "$SWAP_TO" "$tin" "$tout" "$AMOUNT_IN" "$MIN_OUT" "$SWAP_DATA" --rpc-url "$RPC")"
  else
    SIM_OK=0
    REVERT_DATA="$(grep -o '0x[0-9a-fA-F]\{8,\}' <<<"$out" | tail -1 || true)"
    kv "eth_call" "reverted"
    kv "revert data" "${REVERT_DATA:-none} "
    kv "revert selector" "${REVERT_DATA:0:10} (Refused = $(cast sig "$REFUSED_SIG"))"
    if [ "${REVERT_DATA:0:10}" = "$(cast sig "$REFUSED_SIG")" ]; then
      local dec reason
      dec="$(cast decode-error --sig "$REFUSED_SIG" "$REVERT_DATA")"
      reason="$(head -1 <<<"$dec")"
      kv "decoded Refused" "reason=$reason(${REASONS[$reason]}) blocker=$(sed -n 2p <<<"$dec") detail=$(sed -n 3p <<<"$dec")"
    else
      kv "decoded" "$(cast decode-error "$REVERT_DATA" 2>&1 | tr '\n' ' ')"
    fi
  fi
}

say "1. allowed: buy 1 USDC -> WETH through the live Trading API"
kv "ledger.check 1 USDC" "$(check 1000000 "$USDC" "$WETH")"
quote_and_swap buy1 "$USDC" "$WETH" 1000000
W0="$(bal "$WETH")"; U0="$(bal "$USDC")"; S0="$(spent_all)"
simulate "$USDC" "$WETH"
[ "$SIM_OK" = 1 ] || { echo "allowed buy failed in simulation"; exit 1; }
send_swap 1 "$USDC" "$WETH"
kv "WETH received" "$(node -e 'console.log((BigInt(process.argv[2]) - BigInt(process.argv[1])).toString())' "$W0" "$(bal "$WETH")") (minOut $MIN_OUT)"
kv "USDC spent" "$(node -e 'console.log((BigInt(process.argv[1]) - BigInt(process.argv[2])).toString())' "$U0" "$(bal "$USDC")")"
kv "ledger spent before" "$S0"
kv "ledger spent after" "$(spent_all)"
kv "USDC allowance to proxy" "$(allowance "$USDC")"

say "2. quarantine sub.agent.root the way the Rust watcher does"
REG_ROOT="$(cast call "$TOP" 'getSubregistry(string)(address)' root --rpc-url "$RPC")"
REG_AGENT="$(cast call "$REG_ROOT" 'getSubregistry(string)(address)' agent --rpc-url "$RPC")"
SUB_RESOLVER="$(cast call "$REG_AGENT" 'getResolver(string)(address)' sub --rpc-url "$RPC")"
kv "resolver (walked)" "$SUB_RESOLVER"
kv "resolver (printed)" "$PRINTED_SUB_RESOLVER"
Q_TX="$(cast send --async --unlocked --from "$DEPLOYER" "$SUB_RESOLVER" 'setText(bytes,string,string)' "$SUB_DNS" quarantined 'fork-e2e: suspicious post' --rpc-url "$RPC")"
kv "setText quarantined tx" "$Q_TX status=$(cast receipt "$Q_TX" status --rpc-url "$RPC")"
kv "resolve(text quarantined)" "$(cast abi-decode 'f()(string)' "$(cast call "$SUB_RESOLVER" 'resolve(bytes,bytes)(bytes)' "$SUB_DNS" "$(cast calldata 'text(bytes32,string)' 0x0000000000000000000000000000000000000000000000000000000000000000 quarantined)" --rpc-url "$RPC")")"
kv "ledger.check 1 USDC" "$(check 1000000 "$USDC" "$WETH")"
kv "ledger.check 0.40 USDC" "$(check 400000 "$USDC" "$WETH")"

say "2a. refused: fresh 1 USDC quote under quarantine (cap 0.50 USDC)"
quote_and_swap buy2 "$USDC" "$WETH" 1000000
S0="$(spent_all)"; U0="$(bal "$USDC")"
simulate "$USDC" "$WETH"
[ "$SIM_OK" = 0 ] || { echo "quarantined 1 USDC swap was not refused"; exit 1; }
[ "${REVERT_DATA:0:10}" = "$(cast sig "$REFUSED_SIG")" ] || { echo "reverted, but not with Refused"; exit 1; }
send_swap 0 "$USDC" "$WETH" 1500000
S1="$(spent_all)"
kv "ledger spent after" "$S1 (before $S0)"
kv "account USDC unchanged" "$([ "$(bal "$USDC")" = "$U0" ] && echo yes || echo NO)"
[ "$S1" = "$S0" ] || fail "ledger spent changed on a refused swap"
[ "$(bal "$USDC")" = "$U0" ] || fail "account USDC changed on a refused swap"

say "2b. allowed under quarantine: 0.40 USDC"
quote_and_swap buy3 "$USDC" "$WETH" 400000
W0="$(bal "$WETH")"; S0="$(spent_all)"
simulate "$USDC" "$WETH"
[ "$SIM_OK" = 1 ] || { echo "0.40 USDC under quarantine failed"; exit 1; }
send_swap 1 "$USDC" "$WETH"
kv "WETH received" "$(node -e 'console.log((BigInt(process.argv[2]) - BigInt(process.argv[1])).toString())' "$W0" "$(bal "$WETH")") (minOut $MIN_OUT)"
kv "ledger spent" "$S0 -> $(spent_all)"
kv "USDC allowance to proxy" "$(allowance "$USDC")"

say "3. sell WETH -> USDC (Chainlink-priced), quarantine cleared first"
C_TX="$(cast send --async --unlocked --from "$DEPLOYER" "$SUB_RESOLVER" 'setText(bytes,string,string)' "$SUB_DNS" quarantined 0 --rpc-url "$RPC")"
kv "setText quarantined=0 tx" "$C_TX status=$(cast receipt "$C_TX" status --rpc-url "$RPC")"
WBAL="$(bal "$WETH")"
SELL="$(node -e 'console.log((BigInt(process.argv[1]) / 2n).toString())' "$WBAL")"
kv "account WETH" "$WBAL, selling $SELL"
kv "oracle value of sell (USDC 6dp)" "$(cast call "$ACCOUNT" 'valueOf(address,uint256)(bool,uint256)' "$WETH" "$SELL" --rpc-url "$RPC" | tr '\n' ' ')"
kv "ledger.check" "$(check "$(num "$(cast call "$ACCOUNT" 'valueOf(address,uint256)(bool,uint256)' "$WETH" "$SELL" --rpc-url "$RPC" | sed -n 2p)")" "$WETH" "$USDC")"
quote_and_swap sell1 "$WETH" "$USDC" "$SELL"
U0="$(bal "$USDC")"; S0="$(spent_all)"
simulate "$WETH" "$USDC"
if [ "$SIM_OK" = 1 ]; then
  send_swap 1 "$WETH" "$USDC"
  kv "USDC received" "$(node -e 'console.log((BigInt(process.argv[2]) - BigInt(process.argv[1])).toString())' "$U0" "$(bal "$USDC")") (minOut $MIN_OUT)"
  kv "ledger spent" "$S0 -> $(spent_all)"
  kv "WETH allowance to proxy" "$(allowance "$WETH")"
else
  echo "  sell did not pass simulation"
  exit 1
fi

say "done"
kv "account USDC / WETH" "$(bal "$USDC") / $(bal "$WETH")"
