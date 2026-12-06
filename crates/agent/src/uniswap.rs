use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

pub const DEFAULT_BASE: &str = "https://trade-api.gateway.uniswap.org/v1";
pub const SEPOLIA: u64 = 11_155_111;
pub const APPROVAL_PROXY: &str = "0x02E5be68D46DAc0B524905bfF209cf47EE6dB2a9";
pub const AGENT_INFO_HEADER: &str = "x-agent-info";

#[derive(Debug, Clone)]
pub struct QuoteAsk {
    pub token_in: String,
    pub token_out: String,
    pub amount_in: u128,
    pub swapper: String,
    pub slippage_percent: f64,
}

#[derive(Debug, Clone)]
pub struct Quote {
    pub raw: Value,
    pub request_id: String,
    pub amount_in: u128,
    pub amount_out: u128,
    pub min_out: u128,
    pub price_impact: Option<f64>,
    pub route: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwapTx {
    pub to: String,
    pub data: String,
    pub value: String,
}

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

    pub async fn quote(&self, ask: &QuoteAsk) -> Result<Quote> {
        let body = self.post("quote", &self.quote_body(ask)).await?;
        parse_quote(&body)
    }

    pub async fn swap(&self, quote: &Quote) -> Result<SwapTx> {
        let body = self.post("swap", &json!({ "quote": quote.raw, "refreshGasPrice": true })).await?;
        parse_swap(&body)
    }

    fn request(&self, path: &str, body: &Value) -> reqwest::RequestBuilder {
        self.http
            .post(format!("{}/{path}", self.base))
            .header("x-api-key", &self.key)
            .header("x-permit2-disabled", "true")
            .header("x-universal-router-version", "2.1.2")
            .header(AGENT_INFO_HEADER, agent_info())
            .header("accept", "application/json")
            .json(body)
            .timeout(std::time::Duration::from_secs(20))
    }

    async fn post(&self, path: &str, body: &Value) -> Result<Value> {
        let response = self
            .request(path, body)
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

#[must_use]
pub fn agent_info() -> String {
    json!({
        "decision_origin": "autonomous",
        "integration_name": "parole",
        "version": env!("CARGO_PKG_VERSION"),
    })
    .to_string()
}

fn amount(v: &Value) -> Option<u128> {
    v.as_str().and_then(|s| s.parse().ok()).or_else(|| v.as_u64().map(u128::from))
}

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

    #[test]
    fn quote_and_swap_requests_carry_the_agent_info_header() {
        let api = UniswapApi::new("k", DEFAULT_BASE, SEPOLIA);
        for path in ["quote", "swap"] {
            let request = api.request(path, &json!({})).build().unwrap();
            assert_eq!(request.url().as_str(), format!("{DEFAULT_BASE}/{path}"));
            let headers = request.headers();
            assert_eq!(headers.get_all(AGENT_INFO_HEADER).iter().count(), 1, "sent once");
            let raw = headers[AGENT_INFO_HEADER].to_str().unwrap();
            assert!(raw.len() <= 1024 && raw.bytes().all(|b| (0x20..=0x7e).contains(&b)));
            let info: Value = serde_json::from_str(raw).unwrap();
            assert_eq!(info["decision_origin"], "autonomous");
            assert_eq!(info["integration_name"], "parole");
            assert_eq!(info["version"], env!("CARGO_PKG_VERSION"));
            assert_eq!(info.as_object().unwrap().len(), 3);
            assert_eq!(headers["x-permit2-disabled"], "true");
            assert_eq!(headers["x-api-key"], "k");
        }
    }
}
