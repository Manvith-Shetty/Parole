use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirrorAccount {
    pub account: String,
    pub has_key: bool,
}

#[derive(Deserialize)]
struct AccountBody {
    account: Option<String>,
    key: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct TokensBody {
    #[serde(default)]
    tokens: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
struct BalanceBody {
    balance: Option<BalanceInner>,
}

#[derive(Deserialize)]
struct BalanceInner {
    balance: Option<u64>,
}

#[must_use]
pub fn default_mirror(network: &str) -> &'static str {
    if network.contains("mainnet") {
        "https://mainnet-public.mirrornode.hedera.com"
    } else {
        "https://testnet.mirrornode.hedera.com"
    }
}

#[must_use]
pub fn default_usdc(network: &str) -> &'static str {
    if network.contains("mainnet") { "0.0.456858" } else { "0.0.429274" }
}

pub async fn account_by_evm(http: &reqwest::Client, mirror: &str, evm: &str) -> anyhow::Result<Option<MirrorAccount>> {
    let url = format!("{}/api/v1/accounts/{evm}", mirror.trim_end_matches('/'));
    let response = http.get(url).timeout(std::time::Duration::from_secs(10)).send().await?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let body: AccountBody = response.error_for_status()?.json().await?;
    Ok(body.account.map(|account| MirrorAccount {
        account,
        has_key: body.key.is_some_and(|k| !k.is_null()),
    }))
}

pub async fn holds_token(http: &reqwest::Client, mirror: &str, account: &str, token: &str) -> anyhow::Result<bool> {
    let url = format!("{}/api/v1/accounts/{account}/tokens?token.id={token}", mirror.trim_end_matches('/'));
    let body: TokensBody = http
        .get(url)
        .timeout(std::time::Duration::from_secs(10))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(!body.tokens.is_empty())
}

pub async fn hbar_balance(http: &reqwest::Client, mirror: &str, account: &str) -> anyhow::Result<u64> {
    let url = format!("{}/api/v1/accounts/{account}", mirror.trim_end_matches('/'));
    let body: BalanceBody = http
        .get(url)
        .timeout(std::time::Duration::from_secs(10))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(body.balance.and_then(|b| b.balance).unwrap_or(0))
}
