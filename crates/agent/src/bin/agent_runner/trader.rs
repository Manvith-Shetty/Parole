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
    interface IErc20Decimals {
        function decimals() external view returns (uint8);
    }

    #[sol(rpc)]
    interface ILeashLedger {
        function check(address account, uint256 amount, address tokenIn, address tokenOut)
            external view returns (uint8 reason, string blocker, string detail);
        error Refused(uint8 reason, string blocker, string detail);
    }
}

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

const fn default_tokens(chain_id: u64) -> (&'static str, &'static str) {
    if chain_id == 1 {
        ("0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48", "0xC02aaA39b223FE8D0A0e5C4F27eAD9083C756Cc2")
    } else {
        ("0x1c7D4B196Cb0C7B01d743Fbc6116a902379C7238", "0xfFf9976782d46CC05630D1f6eBAb18b2324d6B14")
    }
}

pub(crate) struct Trader {
    agent: String,
    account: Address,
    ledger: Address,
    token_in: Address,
    token_out: Address,
    slippage: f64,
    max_trade: f64,
    explorer: String,
    chain: DynProvider,
    uniswap: UniswapApi,
}

impl Trader {
    pub(crate) fn from_env() -> Option<Self> {
        let get = |k: &str| get_from_env_unsafe::<String>(k).ok().filter(|v| !v.trim().is_empty());
        let (Some(key), Some(account), Some(ledger), Some(rpc), Some(uniswap)) = (
            get("TRADER_KEY"),
            get("LEASH_ACCOUNT"),
            get("LEASH_LEDGER"),
            get("ETH_RPC_URL").or_else(|| get("SEPOLIA_RPC_URL")),
            UniswapApi::from_env(),
        ) else {
            tracing::info!("trading agent off: needs TRADER_KEY, LEASH_ACCOUNT, LEASH_LEDGER, ETH_RPC_URL, UNISWAP_API_KEY");
            return None;
        };
        let (usdc, weth) = default_tokens(uniswap.chain_id());
        let build = || -> anyhow::Result<Self> {
            let signer: PrivateKeySigner = key.trim().trim_start_matches("0x").parse()?;
            let chain = ProviderBuilder::new().wallet(signer).connect_http(rpc.parse()?).erased();
            Ok(Self {
                agent: get("TRADER_AGENT").unwrap_or_else(|| "sub.agent.root".into()),
                account: account.parse()?,
                ledger: ledger.parse()?,
                token_in: get("TRADE_TOKEN_IN").unwrap_or_else(|| usdc.into()).parse()?,
                token_out: get("TRADE_TOKEN_OUT").unwrap_or_else(|| weth.into()).parse()?,
                slippage: get("TRADE_SLIPPAGE").and_then(|s| s.parse().ok()).unwrap_or(0.5),
                max_trade: get("TRADE_MAX_USDC").and_then(|s| s.parse().ok()).unwrap_or(50.0),
                explorer: get("EXPLORER_URL").unwrap_or_else(|| {
                    if uniswap.chain_id() == 1 { "https://etherscan.io".into() } else { "https://sepolia.etherscan.io".into() }
                }),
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

    async fn decimals(&self) -> anyhow::Result<(u8, u8)> {
        let a = IErc20Decimals::new(self.token_in, self.chain.clone()).decimals().call().await?;
        let b = IErc20Decimals::new(self.token_out, self.chain.clone()).decimals().call().await?;
        Ok((a, b))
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

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub(crate) struct Decision {
    pub action: String,
    #[serde(default)]
    pub usdc: f64,
    #[serde(default)]
    pub why: String,
}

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
    news: Option<String>,
    #[serde(default)]
    source: Option<String>,
}

type Steps = Arc<Mutex<Vec<Value>>>;

fn step(steps: &Steps, v: Value) {
    steps.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(v);
}

pub(crate) async fn trade_route(State(runner): State<Arc<Runner>>, headers: HeaderMap, Json(body): Json<TradeRequest>) -> Response {
    if !authorized(&runner, &headers) {
        return refuse(StatusCode::UNAUTHORIZED, "missing or wrong runner token");
    }
    let Some(trader) = runner.trader.as_ref() else {
        return refuse(StatusCode::NOT_FOUND, "the trading agent isn't configured on this runner");
    };
    let (agent, account) = (trader.agent.clone(), format!("{:#x}", trader.account));
    let steps: Steps = Arc::new(Mutex::new(Vec::new()));
    let task_steps = Arc::clone(&steps);
    let task_runner = Arc::clone(&runner);
    let outcome = tokio::spawn(async move {
        let _busy = task_runner.busy.lock().await;
        let Some(trader) = task_runner.trader.as_ref() else {
            return json!({ "status": "failed", "reason": "no trader" });
        };
        run(&task_runner, trader, body, &task_steps).await
    })
    .await
    .unwrap_or_else(|error| json!({ "status": "failed", "reason": format!("the trade task stopped: {error}") }));
    let steps = steps.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    Json(json!({ "agent": agent, "account": account, "outcome": outcome, "steps": steps })).into_response()
}

async fn run(runner: &Arc<Runner>, trader: &Trader, body: TradeRequest, steps: &Steps) -> Value {
    match trader.chain.get_chain_id().await {
        Ok(id) if id == trader.uniswap.chain_id() => {}
        Ok(id) => {
            let message = format!("the RPC is on chain {id} but UNISWAP_CHAIN_ID is {}", trader.uniswap.chain_id());
            step(steps, json!({ "step": "market_failed", "message": message }));
            return json!({ "status": "failed", "reason": "wrong chain" });
        }
        Err(error) => {
            step(steps, json!({ "step": "market_failed", "message": format!("chain id: {error:#}") }));
            return json!({ "status": "failed", "reason": "couldn't reach the chain" });
        }
    }
    let (dec_in, dec_out) = match trader.decimals().await {
        Ok(d) => d,
        Err(error) => {
            step(steps, json!({ "step": "market_failed", "message": format!("token decimals: {error:#}") }));
            return json!({ "status": "failed", "reason": "couldn't read token decimals" });
        }
    };
    let price_line = match trader.uniswap.quote(&trader.ask(10u128.pow(u32::from(dec_in)))).await {
        Ok(q) => {
            let out = q.amount_out as f64 / 10f64.powi(i32::from(dec_out));
            let line = format!("1 unit of the budget token buys {out:.8} of the other (route {})", q.route);
            step(steps, json!({ "step": "market", "source": "uniswap", "quote_out": q.amount_out.to_string(), "route": q.route, "line": line }));
            line
        }
        Err(error) => {
            step(steps, json!({ "step": "market_failed", "message": format!("{error:#}") }));
            return json!({ "status": "failed", "reason": "no market data" });
        }
    };

    let news = body.news.filter(|n| !n.trim().is_empty());
    let mut quarantined = false;
    if let Some(text) = &news {
        let source = clean_source(body.source.as_deref());
        let t = Taint::new(format!("news:{source}"), text);
        step(steps, json!({ "step": "read_untrusted", "taint": t }));
        if runner.watcher.enabled() {
            quarantined = set_quarantine(runner, &trader.agent, Some(&taint::reason(&[t])), steps).await;
        }
    }

    let first = if news.is_some() && !quarantined {
        step(steps, json!({
            "step": "untrusted_skipped",
            "because": "the agent couldn't be quarantined, so it doesn't act on the news",
        }));
        json!({ "pass": "tainted", "traded": false, "skipped": true })
    } else {
        decide_and_trade(runner, trader, &price_line, news.as_deref(), steps, "tainted", dec_in).await
    };

    let mut clean = Value::Null;
    if news.is_some() {
        if quarantined {
            set_quarantine(runner, &trader.agent, None, steps).await;
        }
        clean = decide_and_trade(runner, trader, &price_line, None, steps, "clean", dec_in).await;
    }
    json!({ "status": "done", "with_news": first, "prices_only": clean })
}

fn clean_source(raw: Option<&str>) -> String {
    let cleaned: String = raw
        .unwrap_or("post")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .take(48)
        .collect();
    if cleaned.is_empty() { "post".into() } else { cleaned }
}

async fn set_quarantine(runner: &Arc<Runner>, name: &str, reason: Option<&str>, steps: &Steps) -> bool {
    let providers: Vec<String> = if runner.watcher.mode() == "mock" {
        discover(runner).await.into_iter().map(|d| d.base_url).collect()
    } else {
        Vec::new()
    };
    let mut result = runner.watcher.set(name, reason, &providers).await;
    for wait in [1, 3] {
        if result.is_ok() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_secs(wait)).await;
        result = runner.watcher.set(name, reason, &providers).await;
    }
    match result {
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
    dec_in: u8,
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

    let wanted = decision.usdc.min(trader.max_trade);
    if wanted < decision.usdc {
        step(steps, json!({ "step": "clamped", "pass": label, "asked": decision.usdc, "max": trader.max_trade }));
    }
    let amount = (wanted * 10f64.powi(i32::from(dec_in))).round() as u128;
    trade(trader, amount, steps, label).await
}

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

    let (refusal, gas) = match call.call().await {
        Ok(_) => {
            let estimate = call.estimate_gas().await.unwrap_or(900_000);
            (None, estimate.saturating_mul(13) / 10)
        }
        Err(error) => {
            let decoded = error
                .as_revert_data()
                .and_then(|d| ILeashLedger::Refused::abi_decode(&d).ok());
            let Some(r) = decoded else {
                step(steps, json!({ "step": "simulation_failed", "pass": label, "message": format!("{error:#}") }));
                return json!({ "pass": label, "traded": false, "error": "the trade would fail for a reason other than the mandate" });
            };
            let refusal = json!({
                "reason": REASONS.get(usize::from(r.reason)).copied().unwrap_or("unknown"),
                "blocker": r.blocker,
                "detail": r.detail,
            });
            (Some(refusal), 1_500_000)
        }
    };

    let sent = call.gas(gas).send().await;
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
                "explorer": format!("{}/tx/{hash}", trader.explorer),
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
