use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirrorAccount {
    pub account: String,
    pub has_key: bool,
    pub max_auto_associations: i64,
}

#[derive(Deserialize)]
struct AccountBody {
    account: Option<String>,
    key: Option<serde_json::Value>,
    #[serde(default)]
    max_automatic_token_associations: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TokenRelationship {
    pub token_id: String,
    #[serde(default)]
    pub balance: u64,
    #[serde(default)]
    pub automatic_association: bool,
}

#[derive(Deserialize)]
struct RelationshipsBody {
    #[serde(default)]
    tokens: Vec<TokenRelationship>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct TokenAllowance {
    pub amount: u64,
    pub amount_granted: u64,
}

#[derive(Deserialize)]
struct AllowancesBody {
    #[serde(default)]
    allowances: Vec<AllowanceEntry>,
}

#[derive(Deserialize)]
struct AllowanceEntry {
    spender: String,
    token_id: String,
    amount: u64,
    amount_granted: u64,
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
        max_auto_associations: body.max_automatic_token_associations.unwrap_or(0),
    }))
}

#[must_use]
pub fn can_receive(relationships: &[TokenRelationship], token: &str, max_auto_associations: i64) -> bool {
    if relationships.iter().any(|r| r.token_id == token) {
        return true;
    }
    let used = relationships.iter().filter(|r| r.automatic_association).count();
    max_auto_associations == -1 || usize::try_from(max_auto_associations).is_ok_and(|max| used < max)
}

pub async fn token_relationships(http: &reqwest::Client, mirror: &str, account: &str) -> anyhow::Result<Vec<TokenRelationship>> {
    let url = format!("{}/api/v1/accounts/{account}/tokens?limit=100", mirror.trim_end_matches('/'));
    let body: RelationshipsBody = http
        .get(url)
        .timeout(std::time::Duration::from_secs(10))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(body.tokens)
}

pub async fn token_balance(http: &reqwest::Client, mirror: &str, account: &str, token: &str) -> anyhow::Result<Option<u64>> {
    let url = format!("{}/api/v1/accounts/{account}/tokens?token.id={token}", mirror.trim_end_matches('/'));
    let body: RelationshipsBody = http
        .get(url)
        .timeout(std::time::Duration::from_secs(10))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(body.tokens.into_iter().find(|t| t.token_id == token).map(|t| t.balance))
}

pub async fn token_allowance(
    http: &reqwest::Client,
    mirror: &str,
    owner: &str,
    spender: &str,
    token: &str,
) -> anyhow::Result<Option<TokenAllowance>> {
    let url = format!(
        "{}/api/v1/accounts/{owner}/allowances/tokens?spender.id={spender}&token.id={token}",
        mirror.trim_end_matches('/')
    );
    let body: AllowancesBody = http
        .get(url)
        .timeout(std::time::Duration::from_secs(10))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(body
        .allowances
        .into_iter()
        .find(|a| a.spender == spender && a.token_id == token)
        .map(|a| TokenAllowance { amount: a.amount, amount_granted: a.amount_granted }))
}

#[must_use]
pub fn approved_pulls_in(page: &serde_json::Value, spender: &str, owner: &str, token: &str) -> u64 {
    let Some(transactions) = page.get("transactions").and_then(serde_json::Value::as_array) else {
        return 0;
    };
    transactions
        .iter()
        .filter(|tx| tx.get("result").and_then(serde_json::Value::as_str) == Some("SUCCESS"))
        .filter_map(|tx| tx.get("token_transfers").and_then(serde_json::Value::as_array))
        .map(|transfers| {
            let entry = |t: &serde_json::Value| {
                (
                    t.get("token_id").and_then(serde_json::Value::as_str).unwrap_or_default().to_owned(),
                    t.get("account").and_then(serde_json::Value::as_str).unwrap_or_default().to_owned(),
                    t.get("amount").and_then(serde_json::Value::as_i64).unwrap_or(0),
                    t.get("is_approval").and_then(serde_json::Value::as_bool).unwrap_or(false),
                )
            };
            let entries: Vec<_> = transfers.iter().map(entry).collect();
            let approved = entries.iter().any(|(t, a, amount, approval)| t == token && a == owner && *amount < 0 && *approval);
            if !approved {
                return 0;
            }
            entries
                .iter()
                .filter(|(t, a, amount, _)| t == token && a == spender && *amount > 0)
                .map(|(_, _, amount, _)| amount.unsigned_abs())
                .sum::<u64>()
        })
        .sum()
}

#[must_use]
pub fn latest_timestamp(page: &serde_json::Value) -> Option<String> {
    page.get("transactions")?
        .as_array()?
        .iter()
        .filter_map(|tx| tx.get("consensus_timestamp").and_then(serde_json::Value::as_str))
        .max_by(|a, b| timestamp_key(a).cmp(&timestamp_key(b)))
        .map(ToOwned::to_owned)
}

fn timestamp_key(raw: &str) -> (u64, u64) {
    let (secs, nanos) = raw.split_once('.').unwrap_or((raw, "0"));
    (secs.parse().unwrap_or(0), format!("{nanos:0<9}").parse().unwrap_or(0))
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Pulls {
    pub amount: u64,
    pub through: Option<String>,
    pub complete: bool,
}

pub async fn approved_pulls_after(
    http: &reqwest::Client,
    mirror: &str,
    spender: &str,
    owner: &str,
    token: &str,
    after: Option<&str>,
    max_pages: u32,
) -> anyhow::Result<Pulls> {
    let base = mirror.trim_end_matches('/');
    let since = after.map(|t| format!("&timestamp=gt:{t}")).unwrap_or_default();
    let mut next = Some(format!(
        "/api/v1/transactions?account.id={spender}&transactiontype=CRYPTOTRANSFER&result=success&limit=100&order=asc{since}"
    ));
    let mut pulls = Pulls { amount: 0, through: after.map(ToOwned::to_owned), complete: false };
    let mut pages = 0;
    while let Some(path) = next.take() {
        if pages >= max_pages {
            return Ok(pulls);
        }
        pages += 1;
        let page: serde_json::Value = http
            .get(format!("{base}{path}"))
            .timeout(std::time::Duration::from_secs(10))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        pulls.amount = pulls.amount.saturating_add(approved_pulls_in(&page, spender, owner, token));
        if let Some(latest) = latest_timestamp(&page) {
            pulls.through = Some(latest);
        }
        next = page
            .get("links")
            .and_then(|l| l.get("next"))
            .and_then(serde_json::Value::as_str)
            .filter(|n| !n.is_empty())
            .map(ToOwned::to_owned);
    }
    pulls.complete = true;
    Ok(pulls)
}

#[must_use]
pub fn mirror_transaction_id(transaction: &str) -> Option<String> {
    let (payer, valid_start) = transaction.trim().split_once('@')?;
    let valid_start = valid_start.split(['?', '/']).next().unwrap_or(valid_start);
    let (secs, nanos) = valid_start.split_once('.')?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    (digits(secs) && digits(nanos) && nanos.len() <= 9 && payer.split('.').count() == 3)
        .then(|| format!("{payer}-{secs}-{nanos:0>9}"))
}

pub async fn transaction_seen(http: &reqwest::Client, mirror: &str, transaction: &str) -> anyhow::Result<bool> {
    let id = mirror_transaction_id(transaction).ok_or_else(|| anyhow::anyhow!("{transaction:?} is not a Hedera transaction id"))?;
    let url = format!("{}/api/v1/transactions/{id}", mirror.trim_end_matches('/'));
    let response = http.get(url).timeout(std::time::Duration::from_secs(10)).send().await?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(false);
    }
    let body: TransactionsBody = response.error_for_status()?.json().await?;
    Ok(!body.transactions.is_empty())
}

#[derive(Deserialize)]
struct TransactionsBody {
    #[serde(default)]
    transactions: Vec<serde_json::Value>,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn relation(token: &str, automatic: bool) -> TokenRelationship {
        TokenRelationship { token_id: token.into(), balance: 0, automatic_association: automatic }
    }

    #[test]
    fn an_account_can_receive_a_token_it_holds_or_has_a_free_auto_slot_for() {
        assert!(can_receive(&[relation("0.0.429274", false)], "0.0.429274", 0));
        assert!(!can_receive(&[], "0.0.429274", 0));
        assert!(can_receive(&[], "0.0.429274", -1));
        assert!(can_receive(&[relation("0.0.1", true)], "0.0.429274", 2));
        assert!(!can_receive(&[relation("0.0.1", true), relation("0.0.2", true)], "0.0.429274", 2));
    }

    #[test]
    fn mirror_shapes_parse() {
        let tokens: RelationshipsBody = serde_json::from_str(
            r#"{"tokens":[{"automatic_association":true,"balance":50000,"created_timestamp":"1796560007.038831104","decimals":6,"token_id":"0.0.429274","freeze_status":"UNFROZEN","kyc_status":"NOT_APPLICABLE"}],"links":{"next":null}}"#,
        )
        .unwrap();
        assert_eq!(tokens.tokens, vec![TokenRelationship { token_id: "0.0.429274".into(), balance: 50000, automatic_association: true }]);
        let allowances: AllowancesBody = serde_json::from_str(
            r#"{"allowances":[{"amount":10150000,"amount_granted":10150000,"owner":"0.0.10239069","spender":"0.0.11566941","timestamp":{"from":"1795523383.316233105","to":null},"token_id":"0.0.11512588"}],"links":{"next":null}}"#,
        )
        .unwrap();
        assert_eq!(allowances.allowances[0].amount, 10_150_000);
        let account: AccountBody = serde_json::from_str(r#"{"account":"0.0.5","key":null,"max_automatic_token_associations":-1}"#).unwrap();
        assert_eq!(account.max_automatic_token_associations, Some(-1));
    }

    #[test]
    fn only_approved_transfers_from_the_owner_count_as_pulls() {
        let page = serde_json::json!({
            "transactions": [
                {"result": "SUCCESS", "token_transfers": [
                    {"token_id": "0.0.7", "account": "0.0.100", "amount": -300, "is_approval": true},
                    {"token_id": "0.0.7", "account": "0.0.200", "amount": 300, "is_approval": false}
                ]},
                {"result": "SUCCESS", "token_transfers": [
                    {"token_id": "0.0.7", "account": "0.0.100", "amount": -50, "is_approval": false},
                    {"token_id": "0.0.7", "account": "0.0.200", "amount": 50, "is_approval": false}
                ]},
                {"result": "SUCCESS", "token_transfers": [
                    {"token_id": "0.0.7", "account": "0.0.200", "amount": -120, "is_approval": false},
                    {"token_id": "0.0.7", "account": "0.0.900", "amount": 120, "is_approval": false}
                ]},
                {"result": "INSUFFICIENT_TOKEN_BALANCE", "token_transfers": [
                    {"token_id": "0.0.7", "account": "0.0.100", "amount": -999, "is_approval": true},
                    {"token_id": "0.0.7", "account": "0.0.200", "amount": 999, "is_approval": false}
                ]},
                {"result": "SUCCESS", "token_transfers": [
                    {"token_id": "0.0.8", "account": "0.0.100", "amount": -40, "is_approval": true},
                    {"token_id": "0.0.8", "account": "0.0.200", "amount": 40, "is_approval": false}
                ]}
            ],
            "links": {"next": null}
        });
        assert_eq!(approved_pulls_in(&page, "0.0.200", "0.0.100", "0.0.7"), 300);
        assert_eq!(approved_pulls_in(&serde_json::json!({}), "0.0.200", "0.0.100", "0.0.7"), 0);
    }

    #[test]
    fn the_scan_resumes_after_the_latest_consensus_timestamp() {
        let page = serde_json::json!({
            "transactions": [
                {"consensus_timestamp": "1796560007.000000009"},
                {"consensus_timestamp": "1796560007.1"},
                {"consensus_timestamp": "1796560006.999999999"}
            ]
        });
        assert_eq!(latest_timestamp(&page).as_deref(), Some("1796560007.1"));
        assert_eq!(latest_timestamp(&serde_json::json!({"transactions": []})), None);
    }

    #[test]
    fn sdk_transaction_ids_map_to_mirror_ids() {
        assert_eq!(mirror_transaction_id("0.0.77@1796560000.000000001").as_deref(), Some("0.0.77-1796560000-000000001"));
        assert_eq!(mirror_transaction_id("0.0.77@1796560000.5?scheduled").as_deref(), Some("0.0.77-1796560000-000000005"));
        assert_eq!(mirror_transaction_id("0.0.77@1796560000.120000000/3").as_deref(), Some("0.0.77-1796560000-120000000"));
        assert_eq!(mirror_transaction_id("0.0.77-1796560000-1"), None);
        assert_eq!(mirror_transaction_id("nonsense@1.2"), None);
    }
}
