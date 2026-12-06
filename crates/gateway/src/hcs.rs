use std::str::FromStr;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use common::hedera_wallet::GeneratedWallet;
use hedera::{KeyList, PublicKey, TopicCreateTransaction, TopicId, TopicMessageSubmitTransaction};
use meter::{ComputeEvent, Receipt, Refusal, ServiceAnnouncement, Usage};
use r402_protocol::payment::SettleResponse;
use r402_server::{ResourceServerHooks, SettleContext, SettleResultContext};
use tokio::sync::mpsc;

use crate::env::{Config, HcsConfig};
use crate::ledger::SpendLedger;
use crate::quotes::QuoteStore;

pub async fn create_topic(wallet: &GeneratedWallet, also: &[PublicKey]) -> Result<TopicId> {
    let client = wallet
        .ready_account()
        .and_then(|_| wallet.client())
        .ok_or_else(|| anyhow::anyhow!(wallet.not_ready_message()))?;
    let mut submit = KeyList::new();
    submit.push(wallet.private_key().public_key().into());
    for key in also {
        submit.push((*key).into());
    }
    submit.threshold = Some(1);
    let receipt = TopicCreateTransaction::new()
        .topic_memo("Parole audit trail: payments, refusals, quarantines")
        .submit_key(submit)
        .execute(&client)
        .await
        .context("topic create failed")?
        .get_receipt(&client)
        .await
        .context("topic create did not reach consensus")?;
    receipt.topic_id.context("receipt carried no topic id")
}

const LOG_CAPACITY: usize = 100;
const PUBLISH_ATTEMPTS: u32 = 4;

#[derive(Debug, Default)]
pub struct ReceiptLog {
    entries: Mutex<Vec<Receipt>>,
    refusals: Mutex<Vec<Refusal>>,
}

fn push_capped<T>(log: &Mutex<Vec<T>>, item: T) {
    let mut entries = log.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    entries.push(item);
    let len = entries.len();
    if len > LOG_CAPACITY {
        entries.drain(..len - LOG_CAPACITY);
    }
}

impl ReceiptLog {
    pub fn push(&self, receipt: Receipt) {
        push_capped(&self.entries, receipt);
    }

    #[must_use]
    pub fn snapshot(&self) -> Vec<Receipt> {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub fn push_refusal(&self, refusal: Refusal) {
        push_capped(&self.refusals, refusal);
    }

    #[must_use]
    pub fn refusals(&self) -> Vec<Refusal> {
        self.refusals
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

#[derive(Debug, Clone)]
pub enum HcsMessage {
    Receipt(Receipt),
    Refusal(Refusal),
    Announce(ServiceAnnouncement),
    Teardown(ComputeEvent),
}

impl HcsMessage {
    fn body(&self) -> serde_json::Result<Vec<u8>> {
        match self {
            Self::Receipt(receipt) => serde_json::to_vec(receipt),
            Self::Refusal(refusal) => serde_json::to_vec(refusal),
            Self::Announce(announcement) => serde_json::to_vec(announcement),
            Self::Teardown(event) => serde_json::to_vec(event),
        }
    }

    fn quote_id(&self) -> &str {
        match self {
            Self::Receipt(receipt) => &receipt.quote_id,
            Self::Refusal(refusal) => &refusal.quote_id,
            Self::Announce(announcement) => &announcement.provider,
            Self::Teardown(event) => &event.resource,
        }
    }

    const fn label(&self) -> &'static str {
        match self {
            Self::Receipt(_) => "receipt",
            Self::Refusal(_) => "refusal",
            Self::Announce(_) => "announcement",
            Self::Teardown(_) => "teardown",
        }
    }
}

pub fn spawn_publisher(
    wallet: Arc<GeneratedWallet>,
    cfg: &HcsConfig,
) -> Result<mpsc::UnboundedSender<HcsMessage>> {
    let topic = TopicId::from_str(&cfg.topic_id).context("invalid HCS_TOPIC_ID")?;
    let (tx, mut rx) = mpsc::unbounded_channel::<HcsMessage>();

    tokio::spawn(async move {
        while let Some(message) = rx.recv().await {
            let Ok(body) = message.body() else {
                continue;
            };
            let Some(client) = wallet.ready_account().and_then(|_| wallet.client()) else {
                tracing::warn!(kind = message.label(), "not published to HCS: {}", wallet.not_ready_message());
                continue;
            };
            let mut delay = std::time::Duration::from_millis(500);
            for attempt in 1..=PUBLISH_ATTEMPTS {
                let submitted = TopicMessageSubmitTransaction::new()
                    .topic_id(topic)
                    .message(body.clone())
                    .execute(&client)
                    .await;
                let outcome = match submitted {
                    Ok(response) => response.get_receipt(&client).await.map(|_| ()).map_err(|e| e.to_string()),
                    Err(error) => Err(error.to_string()),
                };
                match outcome {
                    Ok(()) => {
                        tracing::info!(topic = %topic, quote = %message.quote_id(), kind = message.label(), "published to HCS");
                        break;
                    }
                    Err(error) if attempt < PUBLISH_ATTEMPTS => {
                        tracing::warn!(%error, attempt, kind = message.label(), "HCS publish failed; retrying");
                        tokio::time::sleep(delay).await;
                        delay *= 2;
                    }
                    Err(error) => tracing::error!(%error, kind = message.label(), "HCS publish failed; giving up"),
                }
            }
        }
    });

    Ok(tx)
}

#[must_use]
pub fn announcement(cfg: &Config, per_minute: Option<u64>) -> ServiceAnnouncement {
    ServiceAnnouncement {
        per_minute,
        kind: "parole.service.announce.v1".into(),
        provider: cfg.provider.clone(),
        category: cfg.category.clone(),
        model: cfg.model.clone(),
        base_url: cfg.base_url.to_string().trim_end_matches('/').to_owned(),
        network: cfg.network.clone(),
        asset: cfg.asset.symbol.clone(),
        pricing: cfg.pricing,
        announced_at: now_rfc3339(),
    }
}

pub struct ReceiptHook {
    provider: String,
    pay_to: String,
    category: String,
    ledger: Arc<SpendLedger>,
    quotes: Arc<QuoteStore>,
    log: Arc<ReceiptLog>,
    hcs: Option<mpsc::UnboundedSender<HcsMessage>>,
    broker: Option<Arc<crate::compute::Broker>>,
}

impl ReceiptHook {
    #[must_use]
    pub fn new(
        cfg: &Config,
        quotes: Arc<QuoteStore>,
        log: Arc<ReceiptLog>,
        hcs: Option<mpsc::UnboundedSender<HcsMessage>>,
        ledger: Arc<SpendLedger>,
    ) -> Self {
        Self {
            provider: cfg.provider.clone(),
            pay_to: cfg.pay_to.clone(),
            category: cfg.category.clone(),
            ledger,
            quotes,
            log,
            hcs,
            broker: None,
        }
    }

    #[must_use]
    pub fn with_broker(mut self, broker: Option<Arc<crate::compute::Broker>>) -> Self {
        self.broker = broker;
        self
    }

    async fn undo(&self, quote_id: &str, why: &str) {
        self.ledger.release(quote_id);
        let resource = self.quotes.get(quote_id).and_then(|q| q.resource);
        if let (Some(broker), Some(id)) = (&self.broker, resource)
            && let Err(error) = broker.stop(&id, why).await
        {
            tracing::warn!(%error, %id, "could not stop a container whose payment didn't settle");
        }
        tracing::warn!(quote = %quote_id, why, "payment didn't settle; work undone where possible");
    }
}

fn quote_id_from(resource_url: Option<&str>) -> Option<String> {
    let url = url::Url::parse(resource_url?).ok()?;
    url.query_pairs()
        .find(|(k, _)| k == "quote")
        .map(|(_, v)| v.into_owned())
}

pub fn now_rfc3339() -> String {
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_else(|_| String::new())
}

impl ResourceServerHooks for ReceiptHook {
    async fn on_settle_failure(
        &self,
        ctx: &SettleContext,
        error: &r402_protocol::error::FacilitatorError,
    ) -> r402_facilitator::FailureRecovery<SettleResponse> {
        let quote_id = quote_id_from(ctx.resource_url.as_deref()).unwrap_or_default();
        self.undo(&quote_id, &format!("settlement failed: {error}")).await;
        r402_facilitator::FailureRecovery::Propagate
    }

    async fn after_settle(&self, ctx: &SettleResultContext) {
        {
            let SettleResponse::Success {
                payer,
                transaction,
                network,
                ..
            } = &ctx.result
            else {
                let quote_id = quote_id_from(ctx.settle.resource_url.as_deref()).unwrap_or_default();
                self.undo(&quote_id, "the payment was not settled").await;
                return;
            };

            let requirements = &ctx.settle.payment.requirements;
            let quote_id = quote_id_from(ctx.settle.resource_url.as_deref()).unwrap_or_default();
            let quote = self.quotes.get(&quote_id);
            let usage = quote.as_ref().and_then(|q| q.usage).unwrap_or(Usage {
                input_tokens: 0,
                output_tokens: 0,
            });
            let resource = quote.as_ref().and_then(|q| q.resource.clone());
            let mandate_path = quote.and_then(|q| q.mandate_path).unwrap_or_default();

            let receipt = Receipt {
                kind: "x402.hedera.settlement.v1".into(),
                provider: self.provider.clone(),
                quote_id,
                payer: payer.as_ref().map(ToString::to_string).unwrap_or_default(),
                pay_to: self.pay_to.clone(),
                amount: requirements.amount.parse().unwrap_or_else(|_| {
                    tracing::error!(raw = %requirements.amount, "unreadable settled amount; recorded as 0");
                    0
                }),
                asset: requirements.asset.to_string(),
                network: network.to_string(),
                transaction_id: transaction.to_string(),
                usage,
                settled_at: now_rfc3339(),
                mandate_path,
                service: Some(self.category.clone()),
                resource,
            };
            self.ledger.record(&receipt).await;

            tracing::info!(
                payer = %receipt.payer,
                amount = receipt.amount,
                tx = %receipt.transaction_id,
                "payment settled"
            );

            if let Some(tx) = &self.hcs
                && let Err(error) = tx.send(HcsMessage::Receipt(receipt.clone()))
            {
                tracing::warn!(%error, "receipt channel closed");
            }
            self.log.push(receipt);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quote_id_is_read_from_the_resource_url() {
        assert_eq!(
            quote_id_from(Some("http://localhost:4021/v1/infer?quote=abc123")),
            Some("abc123".to_owned())
        );
        assert_eq!(quote_id_from(Some("http://localhost:4021/v1/infer")), None);
        assert_eq!(quote_id_from(None), None);
    }
}
