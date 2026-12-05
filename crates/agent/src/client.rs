use std::str::FromStr;

use anyhow::{Context, Result, bail};
use base64::prelude::{BASE64_STANDARD, Engine as _};
use hedera::{AccountId, PrivateKey};
use meter::{InferResponse, QuoteRequest, QuoteResponse, ServiceManifest};
use r402_client::{AllowedAssets, MaxAmountPerPayment, SpendControlAsset, SpendControls};
use r402_hedera::{HederaExactClient, HederaSigner};
use r402_http::{WithPayments, X402Client};

#[derive(Clone)]
pub struct Wallet {
    pub account_id: AccountId,
    pub private_key: PrivateKey,
}

impl Wallet {
    pub fn new(account_id: &str, private_key: &str) -> Result<Self> {
        Ok(Self {
            account_id: AccountId::from_str(account_id).context("invalid account id")?,
            private_key: parse_private_key(private_key)?,
        })
    }
}

#[derive(Debug, Clone)]
pub struct Offer {
    pub manifest: ServiceManifest,
    pub quote: QuoteResponse,
}

#[derive(Debug, Clone)]
pub struct Settlement {
    pub transaction: String,
    pub network: String,
    pub payer: String,
}

#[derive(Debug)]
pub enum PurchaseOutcome {
    Approved {
        result: Box<InferResponse>,
        settlement: Option<Settlement>,
    },
    MandateRejected {
        reason: String,
    },
    ServiceFailed {
        reason: String,
    },
}

#[derive(Debug)]
pub enum Challenge {
    PaymentRequired {
        requirements: serde_json::Value,
    },
    MandateRejected {
        reason: String,
    },
}

pub struct Client {
    http: reqwest::Client,
    wallet: Wallet,
}

impl Client {
    #[must_use]
    pub fn new(wallet: Wallet) -> Self {
        Self {
            http: reqwest::Client::new(),
            wallet,
        }
    }

    pub async fn quote(&self, base_url: &str, request: &QuoteRequest) -> Result<Offer> {
        let manifest: ServiceManifest = self
            .http
            .get(format!("{base_url}/.well-known/x402"))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await
            .context("manifest was not a ServiceManifest")?;

        let quote: QuoteResponse = self
            .http
            .post(&manifest.quote_url)
            .json(request)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await
            .context("quote was not a QuoteResponse")?;

        Ok(Offer { manifest, quote })
    }

    pub async fn challenge(&self, offer: &Offer, agent_ens_name: &str, signature: Option<&str>) -> Result<Challenge> {
        let url = format!("{}&agent={agent_ens_name}", offer.quote.infer_url);
        let mut request = self.http.post(&url).json(&serde_json::json!({}));
        if let Some(signature) = signature {
            request = request.header(mandate::SIGNATURE_HEADER, signature);
        }
        let response = request
            .send()
            .await
            .context("probe request failed")?;
        let status = response.status();
        let header = response
            .headers()
            .get("payment-required")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| BASE64_STANDARD.decode(v).ok())
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok());
        let body = response.text().await.unwrap_or_default();

        match status {
            reqwest::StatusCode::FORBIDDEN => Ok(Challenge::MandateRejected {
                reason: rejection_reason(body),
            }),
            reqwest::StatusCode::PAYMENT_REQUIRED => Ok(Challenge::PaymentRequired {
                requirements: header
                    .or_else(|| serde_json::from_str(&body).ok())
                    .unwrap_or(serde_json::Value::Null),
            }),
            other => bail!("provider answered {other} to an unpaid request: {body}"),
        }
    }

    pub async fn purchase(
        &self,
        offer: &Offer,
        agent_ens_name: &str,
        budget: u64,
        signature: Option<&str>,
    ) -> Result<PurchaseOutcome> {
        let signer = HederaSigner::new(self.wallet.account_id, self.wallet.private_key.clone());

        let controls = SpendControls {
            max_amount_per_payment: MaxAmountPerPayment::Disabled,
            allowed_assets: AllowedAssets::List(vec![SpendControlAsset {
                network: offer
                    .quote
                    .network
                    .parse()
                    .context("provider advertised an unparsable network")?,
                asset: offer.quote.asset.id.as_str().into(),
                max_amount_per_payment: Some(budget.min(offer.quote.amount).to_string().into()),
            }]),
        };

        let paying = reqwest::Client::new().with_payments(
            X402Client::new()
                .register(HederaExactClient::new(signer))
                .with_spend_controls(controls),
        );

        let url = format!("{}&agent={agent_ens_name}", offer.quote.infer_url);
        let mut request = paying.post(&url).json(&serde_json::json!({}));
        if let Some(signature) = signature {
            request = request.header(mandate::SIGNATURE_HEADER, signature);
        }
        let response = request
            .send()
            .await
            .context("paid request failed")?;

        let status = response.status();
        let settlement = response
            .headers()
            .get("payment-response")
            .and_then(|v| v.to_str().ok())
            .and_then(decode_settlement);
        let body = response.text().await.context("reading response body")?;

        if status == reqwest::StatusCode::FORBIDDEN {
            return Ok(PurchaseOutcome::MandateRejected {
                reason: rejection_reason(body),
            });
        }

        if status == reqwest::StatusCode::BAD_GATEWAY {
            return Ok(PurchaseOutcome::ServiceFailed {
                reason: rejection_reason(body),
            });
        }

        if !status.is_success() {
            if body.contains("insufficient_balance") {
                bail!(
                    "the facilitator rejected the payment: account {} cannot cover {}. \
                     Fund it at https://portal.hedera.com/faucet and retry.",
                    self.wallet.account_id,
                    offer.quote.asset.format(offer.quote.amount)
                );
            }
            bail!("provider returned {status}: {body}");
        }

        let result: InferResponse = serde_json::from_str(&body)
            .with_context(|| format!("unexpected response body: {body}"))?;

        Ok(PurchaseOutcome::Approved {
            result: Box::new(result),
            settlement,
        })
    }
}

fn rejection_reason(body: String) -> String {
    serde_json::from_str::<serde_json::Value>(&body)
        .ok()
        .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_owned))
        .unwrap_or(body)
}

fn decode_settlement(header: &str) -> Option<Settlement> {
    let json: serde_json::Value =
        serde_json::from_slice(&BASE64_STANDARD.decode(header).ok()?).ok()?;
    Some(Settlement {
        transaction: json.get("transaction")?.as_str()?.to_owned(),
        network: json
            .get("network")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_owned(),
        payer: json
            .get("payer")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_owned(),
    })
}

#[must_use]
pub fn hashscan_tx(network: &str, transaction: &str) -> String {
    let net = if network.contains("mainnet") {
        "mainnet"
    } else {
        "testnet"
    };
    format!("https://hashscan.io/{net}/transaction/{transaction}")
}

fn parse_private_key(raw: &str) -> Result<PrivateKey> {
    let trimmed = raw.trim();
    let s = trimmed.strip_prefix("0x").unwrap_or(trimmed);
    [
        PrivateKey::from_str_der(s).ok(),
        PrivateKey::from_str_ecdsa(s).ok(),
        PrivateKey::from_str_ed25519(s).ok(),
        PrivateKey::from_str(s).ok(),
    ]
    .into_iter()
    .flatten()
    .next()
    .context("could not parse private key")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashscan_tx_picks_the_network_from_the_caip2_string() {
        assert_eq!(
            hashscan_tx("hedera:testnet", "0.0.1@1.2"),
            "https://hashscan.io/testnet/transaction/0.0.1@1.2"
        );
        assert_eq!(
            hashscan_tx("hedera:mainnet", "0.0.1@1.2"),
            "https://hashscan.io/mainnet/transaction/0.0.1@1.2"
        );
    }

    #[test]
    fn decode_settlement_reads_the_base64_json_header() {
        let header = BASE64_STANDARD.encode(
            serde_json::json!({
                "transaction": "0.0.1@1.2",
                "network": "hedera:testnet",
                "payer": "0.0.99",
            })
            .to_string(),
        );
        let settlement = decode_settlement(&header).unwrap();
        assert_eq!(settlement.transaction, "0.0.1@1.2");
        assert_eq!(settlement.network, "hedera:testnet");
        assert_eq!(settlement.payer, "0.0.99");
    }

    #[test]
    fn decode_settlement_rejects_garbage() {
        assert!(decode_settlement("not-base64!!").is_none());
    }
}
