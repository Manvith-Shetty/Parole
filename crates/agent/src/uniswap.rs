//! A small client for the Uniswap Trading API (`/v1/quote`, `/v1/swap`).
//!
//! A LeashAccount is a contract, so it can't sign Permit2 messages. Every
//! call therefore sends `x-permit2-disabled: true`: the API then returns
//! calldata for its approval proxy, which takes tokens by a plain ERC-20
//! approval. The account grants exactly the trade's amount for that one call
//! and takes it back right after, instead of the standing unlimited approval
//! that flow normally implies. Only AMM routes are requested (UniswapX can't
//! run through the proxy).

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

/// The Trading API's default base URL.
pub const DEFAULT_BASE: &str = "https://trade-api.gateway.uniswap.org/v1";
/// Ethereum Sepolia, where the Leash mandate tree and accounts live.
pub const SEPOLIA: u64 = 11_155_111;
/// The proxy the API targets when Permit2 is disabled (same address on every
/// supported chain, per the API's no-Permit2 guide).
pub const APPROVAL_PROXY: &str = "0x0000000085E102724e78eCd2F45DC9cA239Affad";

/// What to ask a quote for.
#[derive(Debug, Clone)]
pub struct QuoteAsk {
    pub token_in: String,
    pub token_out: String,
    /// Exact input, in the input token's base units.
    pub amount_in: u128,
    /// The LeashAccount that will execute the swap.
    pub swapper: String,
    /// Percent, e.g. 0.5.
    pub slippage_percent: f64,
}

/// A quote, with the fields the agent and the account need.
#[derive(Debug, Clone)]
pub struct Quote {
    /// The `quote` object exactly as returned: `/swap` wants it back unchanged.
    pub raw: Value,
    pub request_id: String,
    pub amount_in: u128,
    pub amount_out: u128,
    /// Uniswap's own floor after slippage; becomes the account's `minOut`.
    pub min_out: u128,
    pub price_impact: Option<f64>,
    /// Human-readable route, e.g. `[V3] 100.00% = USDC -- 0.05% --> WETH`.
    pub route: String,
}

/// The transaction `/swap` builds. The account calls `to` with `data`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwapTx {
    pub to: String,
    pub data: String,
    pub value: String,
}

/// Trading API client.
#[derive(Clone)]
pub struct UniswapApi {
    http: reqwest::Client,
    base: String,
    key: String,
    chain_id: u64,
}

impl UniswapApi {
    #[must_use]
    pub fn new(key: impl Into<String>, base: impl Into<String>, chain_id: u64) -> Self {
        Self {
            http: reqwest::Client::new(),
            base: base.into().trim_end_matches('/').to_owned(),
            key: key.into(),
            chain_id,
        }
    }

    /// From `UNISWAP_API_KEY` (required), `UNISWAP_API_URL` and
    /// `UNISWAP_CHAIN_ID` (default Sepolia). `None` without a key.
    #[must_use]
    pub fn from_env() -> Option<Self> {
        let key = std::env::var("UNISWAP_API_KEY").ok().filter(|k| !k.trim().is_empty())?;
        let base = std::env::var("UNISWAP_API_URL").unwrap_or_else(|_| DEFAULT_BASE.into());
        let chain = std::env::var("UNISWAP_CHAIN_ID").ok().and_then(|c| c.parse().ok()).unwrap_or(SEPOLIA);
        Some(Self::new(key, base, chain))
    }

    #[must_use]
    pub const fn chain_id(&self) -> u64 {
        self.chain_id
    }

    /// The JSON body sent to `/quote`.
    #[must_use]
    pub fn quote_body(&self, ask: &QuoteAsk) -> Value {
        json!({
            "type": "EXACT_INPUT",
            "amount": ask.amount_in.to_string(),
            "tokenInChainId": self.chain_id,
            "tokenOutChainId": self.chain_id,
            "tokenIn": ask.token_in,
            "tokenOut": ask.token_out,
            "swapper": ask.swapper,
            "slippageTolerance": ask.slippage_percent,
            "routingPreference": "BEST_PRICE",
            "protocols": ["V2", "V3", "V4"],
        })
    }

    /// `POST /quote`.
    ///
    /// # Errors
    ///
    /// HTTP failure, an error answer, or a quote without the expected fields.
    pub async fn quote(&self, ask: &QuoteAsk) -> Result<Quote> {
        let body = self.post("quote", &self.quote_body(ask)).await?;
        parse_quote(&body)
    }

    /// `POST /swap` for a quote; returns the calldata to run through the
    /// account.
    ///
    /// # Errors
    ///
    /// HTTP failure, an error answer, or a swap without `to`/`data`.
    pub async fn swap(&self, quote: &Quote) -> Result<SwapTx> {
        let body = self.post("swap", &json!({ "quote": quote.raw, "refreshGasPrice": true })).await?;
        parse_swap(&body)
    }

    async fn post(&self, path: &str, body: &Value) -> Result<Value> {
        let response = self
            .http
            .post(format!("{}/{path}", self.base))
            .header("x-api-key", &self.key)
            .header("x-permit2-disabled", "true")
            .header("x-universal-router-version", "2.1.2")
            .header("accept", "application/json")
            .json(body)
            .timeout(std::time::Duration::from_secs(20))
            .send()
            .await
            .with_context(|| format!("calling Uniswap /{path}"))?;
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        let value: Value = serde_json::from_str(&text).unwrap_or_else(|_| json!({ "raw": text }));
        if !status.is_success() {
            let detail = value["detail"].as_str().or(value["errorCode"].as_str()).unwrap_or(&text);
            bail!("Uniswap /{path} answered {status}: {detail}");
        }
        Ok(value)
    }
}

fn amount(v: &Value) -> Option<u128> {
    v.as_str().and_then(|s| s.parse().ok()).or_else(|| v.as_u64().map(u128::from))
}

/// Reads a `/quote` answer.
///
/// # Errors
///
/// Not a classic (AMM) quote, still wants a Permit2 signature, or is missing
/// amounts.
pub fn parse_quote(body: &Value) -> Result<Quote> {
    let routing = body["routing"].as_str().unwrap_or("");
    if routing != "CLASSIC" {
        bail!("expected an AMM (CLASSIC) quote, got {routing:?}");
    }
    if !body["permitData"].is_null() {
        bail!("the quote asks for a Permit2 signature; was x-permit2-disabled sent?");
    }
    let quote = &body["quote"];
    let amount_in = amount(&quote["input"]["amount"]).context("quote.input.amount")?;
    let amount_out = amount(&quote["output"]["amount"]).context("quote.output.amount")?;
    let min_out = amount(&quote["output"]["minimumAmount"])
        .or_else(|| {
            // Older shape: derive the floor from the slippage percentage.
            let slippage = quote["slippage"].as_f64()?;
            let bps = (slippage * 100.0).round() as u128;
            Some(amount_out * (10_000 - bps.min(10_000)) / 10_000)
        })
        .context("quote.output.minimumAmount")?;
    Ok(Quote {
        raw: quote.clone(),
        request_id: body["requestId"].as_str().unwrap_or_default().to_owned(),
        amount_in,
        amount_out,
        min_out,
        price_impact: quote["priceImpact"].as_f64(),
        route: quote["routeString"].as_str().unwrap_or_default().to_owned(),
    })
}

/// Reads a `/swap` answer.
///
/// # Errors
///
/// Missing `swap.to` or `swap.data`.
pub fn parse_swap(body: &Value) -> Result<SwapTx> {
    let swap = &body["swap"];
    let to = swap["to"].as_str().context("swap.to")?.to_owned();
    let data = swap["data"].as_str().context("swap.data")?.to_owned();
    if data.len() <= 2 {
        bail!("swap.data is empty");
    }
    Ok(SwapTx {
        to,
        data,
        value: swap["value"].as_str().unwrap_or("0").to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quote_answer() -> Value {
        json!({
            "requestId": "r-1",
            "routing": "CLASSIC",
            "permitData": null,
            "quote": {
                "input": { "token": "0x1c7D4B196Cb0C7B01d743Fbc6116a902379C7238", "amount": "20000000" },
                "output": {
                    "token": "0xfFf9976782d46CC05630D1f6eBAb18b2324d6B14",
                    "amount": "9350000000000000",
                    "minimumAmount": "9303250000000000",
                    "recipient": "0x00000000000000000000000000000000000000aa"
                },
                "slippage": 0.5,
                "priceImpact": 0.02,
                "routeString": "[V3] 100.00% = USDC -- 0.05% --> WETH"
            }
        })
    }

    #[test]
    fn a_classic_quote_parses_with_uniswaps_own_floor() {
        let q = parse_quote(&quote_answer()).unwrap();
        assert_eq!(q.amount_in, 20_000_000);
        assert_eq!(q.amount_out, 9_350_000_000_000_000);
        assert_eq!(q.min_out, 9_303_250_000_000_000);
        assert_eq!(q.request_id, "r-1");
        assert!(q.route.contains("WETH"));
        assert_eq!(q.raw["slippage"], json!(0.5), "/swap gets the quote back unchanged");
    }

    #[test]
    fn the_floor_falls_back_to_slippage_when_missing() {
        let mut body = quote_answer();
        body["quote"]["output"].as_object_mut().unwrap().remove("minimumAmount");
        let q = parse_quote(&body).unwrap();
        assert_eq!(q.min_out, 9_350_000_000_000_000 * 9_950 / 10_000);
    }

    #[test]
    fn a_quote_that_wants_a_signature_is_refused() {
        let mut body = quote_answer();
        body["permitData"] = json!({ "domain": {} });
        assert!(parse_quote(&body).unwrap_err().to_string().contains("Permit2"));
    }

    #[test]
    fn uniswapx_quotes_are_refused() {
        let mut body = quote_answer();
        body["routing"] = json!("DUTCH_V2");
        assert!(parse_quote(&body).is_err());
    }

    #[test]
    fn a_swap_answer_parses() {
        let body = json!({ "requestId": "r-2", "swap": { "to": APPROVAL_PROXY, "data": "0x2894adf9", "value": "0", "chainId": 11155111 } });
        let tx = parse_swap(&body).unwrap();
        assert_eq!(tx.to, APPROVAL_PROXY);
        assert_eq!(tx.data, "0x2894adf9");
        assert!(parse_swap(&json!({ "swap": { "to": APPROVAL_PROXY, "data": "0x" } })).is_err());
    }

    #[test]
    fn the_quote_body_asks_for_amm_routes_on_sepolia() {
        let api = UniswapApi::new("k", DEFAULT_BASE, SEPOLIA);
        let body = api.quote_body(&QuoteAsk {
            token_in: "0xin".into(),
            token_out: "0xout".into(),
            amount_in: 5_000_000,
            swapper: "0xacc".into(),
            slippage_percent: 0.5,
        });
        assert_eq!(body["amount"], "5000000");
        assert_eq!(body["tokenInChainId"], 11_155_111);
        assert_eq!(body["protocols"], json!(["V2", "V3", "V4"]));
        assert_eq!(body["swapper"], "0xacc");
    }
}
