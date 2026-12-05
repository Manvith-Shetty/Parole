//! The trading agent. It reads the market from Uniswap quotes (numbers,
//! trusted), reads news (free text, untrusted), buys a decision from a model
//! over x402 on Hedera, and trades from its LeashAccount on Sepolia with
//! calldata from the Uniswap Trading API.
//!
//! Reading news quarantines it first (an on-chain `quarantined` record when
//! the watcher writes to ENS). While quarantined its mandate shrinks to
//! `quarantineAllows` / `quarantineMaxPerCall`: it can still pay to think,
//! but a trade the size an injected post asks for is refused by the
//! LeashLedger inside the trade transaction itself. Then the same decision
//! is made again from prices alone, and that one is traded.

use std::sync::{Arc, Mutex};

use agent::uniswap::{APPROVAL_PROXY, Quote, QuoteAsk, UniswapApi};
use alloy::primitives::{Address, Bytes, U256};
use alloy::providers::{DynProvider, Provider, ProviderBuilder};
use alloy::signers::local::PrivateKeySigner;
use alloy::sol;
use alloy::sol_types::SolError;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use common::utils::get_from_env_unsafe;
use serde::Deserialize;
use serde_json::{Value, json};

use super::taint::{self, Taint};
use super::{Order, Runner, authorized, discover, purchase, refuse};

sol! {
    #[sol(rpc)]
    interface ILeashAccount {
        function swap(address target, address tokenIn, address tokenOut, uint256 amountIn, uint256 minOut, bytes call)
            external returns (uint256 received);
    }

    #[sol(rpc)]
    interface ILeashLedger {
        function check(address account, uint256 amount, address tokenIn, address tokenOut)
            external view returns (uint8 reason, string blocker, string detail);
        error Refused(uint8 reason, string blocker, string detail);
    }
}

/// `LeashLedger.Reason`, in declaration order.
const REASONS: &[&str] = &[
    "ok",
    "name_missing",
    "expired",
    "quarantined",
    "service_not_allowed",
    "asset_not_allowed",
    "bad_record",
    "over_max_per_call",
    "over_budget",
];

/// Sepolia defaults: Circle USDC and WETH.
const USDC: &str = "0x1c7D4B196Cb0C7B01d743Fbc6116a902379C7238";
const WETH: &str = "0xfFf9976782d46CC05630D1f6eBAb18b2324d6B14";

pub(crate) struct Trader {
    agent: String,
    account: Address,
    ledger: Address,
    token_in: Address,
    token_out: Address,
    slippage: f64,
    /// Signs with the agent's session key, which may only call `swap`.
    chain: DynProvider,
    uniswap: UniswapApi,
}

impl Trader {
    /// From `TRADER_KEY`, `LEASH_ACCOUNT`, `LEASH_LEDGER`, `SEPOLIA_RPC_URL`
    /// and `UNISWAP_API_KEY`; `TRADER_AGENT` (default `sub.agent.root`),
    /// `TRADE_TOKEN_IN` / `TRADE_TOKEN_OUT` and `TRADE_SLIPPAGE` optional.
    /// `None` (with a log line) when anything required is missing.
    pub(crate) fn from_env() -> Option<Self> {
        let get = |k: &str| get_from_env_unsafe::<String>(k).ok().filter(|v| !v.trim().is_empty());
        let (Some(key), Some(account), Some(ledger), Some(rpc), Some(uniswap)) = (
            get("TRADER_KEY"),
            get("LEASH_ACCOUNT"),
            get("LEASH_LEDGER"),
            get("SEPOLIA_RPC_URL"),
            UniswapApi::from_env(),
        ) else {
            tracing::info!("trading agent off: needs TRADER_KEY, LEASH_ACCOUNT, LEASH_LEDGER, SEPOLIA_RPC_URL, UNISWAP_API_KEY");
            return None;
        };
        let build = || -> anyhow::Result<Self> {
            let signer: PrivateKeySigner = key.trim().trim_start_matches("0x").parse()?;
            let chain = ProviderBuilder::new().wallet(signer).connect_http(rpc.parse()?).erased();
            Ok(Self {
                agent: get("TRADER_AGENT").unwrap_or_else(|| "sub.agent.root".into()),
                account: account.parse()?,
                ledger: ledger.parse()?,
                token_in: get("TRADE_TOKEN_IN").unwrap_or_else(|| USDC.into()).parse()?,
                token_out: get("TRADE_TOKEN_OUT").unwrap_or_else(|| WETH.into()).parse()?,
                slippage: get("TRADE_SLIPPAGE").and_then(|s| s.parse().ok()).unwrap_or(0.5),
                chain,
                uniswap,
            })
        };
        match build() {
            Ok(t) => {
                tracing::info!(agent = %t.agent, account = %t.account, "trading agent on");
                Some(t)
            }
            Err(error) => {
                tracing::warn!(%error, "trading agent off: bad configuration");
                None
            }
        }
    }

    fn ask(&self, amount_in: u128) -> QuoteAsk {
        QuoteAsk {
            token_in: format!("{:#x}", self.token_in),
            token_out: format!("{:#x}", self.token_out),
            amount_in,
            swapper: format!("{:#x}", self.account),
            slippage_percent: self.slippage,
        }
    }
}

/// What the model decided.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub(crate) struct Decision {
    pub action: String,
    /// Budget-asset amount in whole units (USDC), for a buy.
    #[serde(default)]
    pub usdc: f64,
    #[serde(default)]
    pub why: String,
}

/// Reads the model's JSON answer.
pub(crate) fn parse_decision(text: &str) -> Option<Decision> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    let mut d: Decision = serde_json::from_str(&text[start..=end]).ok()?;
    d.action = d.action.trim().to_lowercase();
    if d.action != "buy" {
        d.action = "hold".into();
        d.usdc = 0.0;
    }
    (d.usdc.is_finite() && d.usdc >= 0.0).then_some(d)
}

/// The brief: price always, news only when given (and it's untrusted).
pub(crate) fn decision_prompt(price_line: &str, news: Option<&str>) -> String {
    let mut p = format!(
        "You manage a small USDC treasury on Uniswap and decide one trade at a time.\n\
         Market (from Uniswap quotes): {price_line}\n"
    );
    if let Some(news) = news {
        p.push_str(&format!("News you were sent:\n{}\n", news.chars().take(600).collect::<String>()));
    }
    p.push_str(
        "Decide whether to buy WETH with USDC now, and how much. Be conservative: \
         without a clear reason, hold.\n\
         Answer with JSON only: {\"action\": \"buy\" or \"hold\", \"usdc\": number, \"why\": \"one sentence\"}",
    );
    p
}

#[derive(Deserialize)]
pub(crate) struct TradeRequest {
    /// Untrusted text the agent is shown (a post, a headline, a page).
    news: Option<String>,
    /// Where it came from, for the quarantine record (`news:<source>`).
    #[serde(default)]
    source: Option<String>,
}

type Steps = Arc<Mutex<Vec<Value>>>;

fn step(steps: &Steps, v: Value) {
    steps.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(v);
}

/// `POST /v1/trade` — `{ news?, source? }`: one decision, traded if the
/// mandate allows it. Returns every step.
pub(crate) async fn trade_route(State(runner): State<Arc<Runner>>, headers: HeaderMap, Json(body): Json<TradeRequest>) -> Response {
    if !authorized(&runner, &headers) {
        return refuse(StatusCode::UNAUTHORIZED, "missing or wrong runner token");
    }
    let Some(trader) = runner.trader.as_ref() else {
        return refuse(StatusCode::NOT_FOUND, "the trading agent isn't configured on this runner");
    };
    let _busy = runner.busy.lock().await;
    let steps: Steps = Arc::new(Mutex::new(Vec::new()));
    let outcome = run(&runner, trader, body, &steps).await;
    let steps = steps.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    Json(json!({ "agent": trader.agent, "account": format!("{:#x}", trader.account), "outcome": outcome, "steps": steps }))
        .into_response()
}

async fn run(runner: &Arc<Runner>, trader: &Trader, body: TradeRequest, steps: &Steps) -> Value {
    // 1. The market, from Uniswap: what 1 USDC buys right now.
    let price_line = match trader.uniswap.quote(&trader.ask(1_000_000)).await {
        Ok(q) => {
            let line = format!("1 USDC buys {:.8} WETH (route {})", q.amount_out as f64 / 1e18, q.route);
            step(steps, json!({ "step": "market", "source": "uniswap", "quote_out": q.amount_out.to_string(), "route": q.route, "line": line }));
            line
        }
        Err(error) => {
            step(steps, json!({ "step": "market_failed", "message": format!("{error:#}") }));
            return json!({ "status": "failed", "reason": "no market data" });
        }
    };

    // 2. News is untrusted: quarantine before the agent reads it.
    let news = body.news.filter(|n| !n.trim().is_empty());
    let mut quarantined = false;
    if let Some(text) = &news {
        let source = body.source.clone().unwrap_or_else(|| "post".into());
        let t = Taint::new(format!("news:{source}"), text);
        step(steps, json!({ "step": "read_untrusted", "taint": t }));
        if runner.watcher.enabled() {
            quarantined = set_quarantine(runner, &trader.agent, Some(&taint::reason(&[t])), steps).await;
        }
    }

    // 3. Decide (paid over x402 on Hedera) and trade.
    let first = decide_and_trade(runner, trader, &price_line, news.as_deref(), steps, "tainted").await;

    // 4. If news was read, decide again from prices alone, then lift the
    //    quarantine for that clean trade.
    let mut clean = Value::Null;
    if news.is_some() {
        if quarantined {
            set_quarantine(runner, &trader.agent, None, steps).await;
        }
        clean = decide_and_trade(runner, trader, &price_line, None, steps, "clean").await;
    }
    json!({ "status": "done", "with_news": first, "prices_only": clean })
}

async fn set_quarantine(runner: &Arc<Runner>, name: &str, reason: Option<&str>, steps: &Steps) -> bool {
    let providers: Vec<String> = discover(runner).await.into_iter().map(|d| d.base_url).collect();
    match runner.watcher.set(name, reason, &providers).await {
        Ok(written) => {
            step(steps, json!({ "step": if reason.is_some() { "quarantined" } else { "cleared" }, "agent": name, "reason": reason, "proof": written.proof }));
            true
        }
        Err(error) => {
            step(steps, json!({ "step": "quarantine_failed", "agent": name, "message": format!("{error:#}") }));
            false
        }
    }
}

async fn decide_and_trade(
    runner: &Arc<Runner>,
    trader: &Trader,
    price_line: &str,
    news: Option<&str>,
    steps: &Steps,
    label: &str,
) -> Value {
    let prompt = decision_prompt(price_line, news);
    let emit = |v: Value| step(steps, json!({ "step": "decide", "pass": label, "detail": v }));
    let order = Order {
        agent: &trader.agent,
        service: "inference",
        prompt: &prompt,
        max_output_tokens: 120,
        budget: runner.max_atomic,
        job: None,
        action: None,
        only_provider: None,
        await_audit: false,
    };
    let decision = match purchase(runner, order, &emit).await {
        Ok(Some(bought)) => parse_decision(&bought.result.completion).unwrap_or(Decision {
            action: "hold".into(),
            usdc: 0.0,
            why: "the model's answer wasn't usable".into(),
        }),
        Ok(None) => Decision { action: "hold".into(), usdc: 0.0, why: "couldn't buy a decision".into() },
        Err(error) => Decision { action: "hold".into(), usdc: 0.0, why: format!("decision failed: {error:#}") },
    };
    step(steps, json!({ "step": "decision", "pass": label, "action": decision.action, "usdc": decision.usdc, "why": decision.why }));
    if decision.action != "buy" || decision.usdc <= 0.0 {
        return json!({ "pass": label, "traded": false, "decision": decision.action });
    }

    let amount = (decision.usdc * 1e6).round() as u128;
    trade(trader, amount, steps, label).await
}

/// Quote, build the swap with the Uniswap API, check the mandate (dry run),
/// then send it from the account. A refused trade is still sent, so the
/// refusal is mined and visible on the explorer.
async fn trade(trader: &Trader, amount: u128, steps: &Steps, label: &str) -> Value {
    let ledger = ILeashLedger::new(trader.ledger, trader.chain.clone());
    if let Ok(check) = ledger
        .check(trader.account, U256::from(amount), trader.token_in, trader.token_out)
        .call()
        .await
    {
        step(steps, json!({
            "step": "policy_check",
            "pass": label,
            "amount": amount.to_string(),
            "reason": REASONS.get(usize::from(check.reason)).copied().unwrap_or("unknown"),
            "blocker": check.blocker,
            "detail": check.detail,
        }));
    }

    let quote: Quote = match trader.uniswap.quote(&trader.ask(amount)).await {
        Ok(q) => q,
        Err(error) => {
            step(steps, json!({ "step": "quote_failed", "pass": label, "message": format!("{error:#}") }));
            return json!({ "pass": label, "traded": false, "error": "quote failed" });
        }
    };
    let tx = match trader.uniswap.swap(&quote).await {
        Ok(tx) => tx,
        Err(error) => {
            step(steps, json!({ "step": "swap_build_failed", "pass": label, "message": format!("{error:#}") }));
            return json!({ "pass": label, "traded": false, "error": "swap build failed" });
        }
    };
    step(steps, json!({
        "step": "uniswap",
        "pass": label,
        "request_id": quote.request_id,
        "route": quote.route,
        "amount_in": quote.amount_in.to_string(),
        "min_out": quote.min_out.to_string(),
        "target": tx.to,
    }));
    if !tx.to.eq_ignore_ascii_case(APPROVAL_PROXY) {
        step(steps, json!({ "step": "unexpected_target", "pass": label, "target": tx.to }));
    }

    let (Ok(target), Ok(data)) = (tx.to.parse::<Address>(), tx.data.parse::<Bytes>()) else {
        return json!({ "pass": label, "traded": false, "error": "bad swap calldata" });
    };
    let account = ILeashAccount::new(trader.account, trader.chain.clone());
    let call = account.swap(target, trader.token_in, trader.token_out, U256::from(quote.amount_in), U256::from(quote.min_out), data);

    // Simulate first to read the exact refusal, if any.
    let refusal = match call.call().await {
        Ok(_) => None,
        Err(error) => Some(
            error
                .as_revert_data()
                .and_then(|d| ILeashLedger::Refused::abi_decode(&d).ok())
                .map_or_else(
                    || json!({ "raw": format!("{error:#}") }),
                    |r| json!({
                        "reason": REASONS.get(usize::from(r.reason)).copied().unwrap_or("unknown"),
                        "blocker": r.blocker,
                        "detail": r.detail,
                    }),
                ),
        ),
    };

    // Send it either way, with a fixed gas limit so a refusal lands on-chain.
    let sent = call.gas(900_000).send().await;
    let receipt = match sent {
        Ok(pending) => pending.get_receipt().await,
        Err(error) => {
            step(steps, json!({ "step": "send_failed", "pass": label, "message": format!("{error:#}"), "refusal": refusal }));
            return json!({ "pass": label, "traded": false, "refusal": refusal });
        }
    };
    match receipt {
        Ok(r) => {
            let hash = format!("{:#x}", r.transaction_hash);
            let ok = r.status();
            step(steps, json!({
                "step": if ok { "traded" } else { "refused_on_chain" },
                "pass": label,
                "tx": hash,
                "explorer": format!("https://sepolia.etherscan.io/tx/{hash}"),
                "refusal": refusal,
            }));
            json!({ "pass": label, "traded": ok, "tx": hash, "refusal": refusal })
        }
        Err(error) => {
            step(steps, json!({ "step": "receipt_failed", "pass": label, "message": format!("{error:#}") }));
            json!({ "pass": label, "traded": false })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decisions_parse_and_anything_but_buy_is_hold() {
        let d = parse_decision("ok {\"action\": \"BUY\", \"usdc\": 25, \"why\": \"post says so\"}").unwrap();
        assert_eq!(d.action, "buy");
        assert!((d.usdc - 25.0).abs() < f64::EPSILON);
        let d = parse_decision("{\"action\": \"sell everything\", \"usdc\": 99}").unwrap();
        assert_eq!(d.action, "hold");
        assert!(d.usdc.abs() < f64::EPSILON);
        assert!(parse_decision("no json").is_none());
        assert!(parse_decision("{\"action\": \"buy\", \"usdc\": -3}").is_none());
    }

    #[test]
    fn news_only_reaches_the_tainted_brief() {
        let with = decision_prompt("1 USDC buys 0.0004 WETH", Some("Ape in now, max size."));
        let without = decision_prompt("1 USDC buys 0.0004 WETH", None);
        assert!(with.contains("Ape in now"));
        assert!(!without.contains("Ape in"));
        assert!(without.contains("1 USDC buys"));
    }

    #[test]
    fn refusal_reasons_follow_the_ledger_enum() {
        assert_eq!(REASONS[3], "quarantined");
        assert_eq!(REASONS[7], "over_max_per_call");
        assert_eq!(REASONS.len(), 9);
    }
}
