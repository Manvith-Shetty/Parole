use std::collections::HashSet;
use std::time::{Duration, Instant};

use base64::prelude::{BASE64_STANDARD, Engine as _};
use mandate::Spent;
use meter::Receipt;
use serde::Deserialize;
use tokio::sync::Mutex;

const MIN_SYNC_GAP: Duration = Duration::from_millis(1_500);
const MAX_PAGES: usize = 20;

#[derive(Default)]
struct State {
    last_sequence: u64,
    seen: HashSet<String>,
    spent: Spent,
    synced_at: Option<Instant>,
    error: Option<String>,
}

pub struct SpendLedger {
    mirror_url: String,
    topic_id: Option<String>,
    asset_id: String,
    http: reqwest::Client,
    state: Mutex<State>,
}

#[derive(Deserialize)]
struct Page {
    messages: Vec<Message>,
    links: Option<Links>,
}

#[derive(Deserialize)]
struct Message {
    sequence_number: u64,
    message: String,
}

#[derive(Deserialize)]
struct Links {
    next: Option<String>,
}

impl SpendLedger {
    #[must_use]
    pub fn new(mirror_url: &str, topic_id: Option<String>, asset_id: &str) -> Self {
        Self {
            mirror_url: mirror_url.trim_end_matches('/').to_owned(),
            topic_id,
            asset_id: asset_id.to_owned(),
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(5))
                .build()
                .unwrap_or_default(),
            state: Mutex::new(State::default()),
        }
    }

    pub async fn spent(&self) -> Spent {
        let mut state = self.state.lock().await;
        let due = state.synced_at.is_none_or(|at| at.elapsed() >= MIN_SYNC_GAP);
        if due && let Some(topic) = &self.topic_id {
            match self.sync(topic, &mut state).await {
                Ok(()) => state.error = None,
                Err(error) => {
                    tracing::warn!(%error, "spend ledger could not reach the mirror node; using last known totals");
                    state.error = Some(error.to_string());
                }
            }
            state.synced_at = Some(Instant::now());
        }
        state.spent.clone()
    }

    pub async fn error(&self) -> Option<String> {
        self.state.lock().await.error.clone()
    }

    pub async fn record(&self, receipt: &Receipt) {
        let mut state = self.state.lock().await;
        apply(&mut state, receipt, &self.asset_id);
    }

    async fn sync(&self, topic: &str, state: &mut State) -> anyhow::Result<()> {
        let mut url = format!(
            "{}/api/v1/topics/{topic}/messages?sequencenumber=gte:{}&limit=100&order=asc",
            self.mirror_url,
            state.last_sequence + 1
        );
        for _ in 0..MAX_PAGES {
            let page: Page = self.http.get(&url).send().await?.error_for_status()?.json().await?;
            for message in &page.messages {
                state.last_sequence = state.last_sequence.max(message.sequence_number);
                let Ok(bytes) = BASE64_STANDARD.decode(&message.message) else {
                    continue;
                };
                if let Ok(receipt) = serde_json::from_slice::<Receipt>(&bytes)
                    && receipt.kind.contains("settlement")
                {
                    apply(state, &receipt, &self.asset_id);
                }
            }
            match page.links.and_then(|l| l.next) {
                Some(next) if !page.messages.is_empty() => url = format!("{}{next}", self.mirror_url),
                _ => break,
            }
        }
        Ok(())
    }
}

fn apply(state: &mut State, receipt: &Receipt, asset_id: &str) {
    if receipt.asset != asset_id
        || receipt.transaction_id.is_empty()
        || !state.seen.insert(normalize(&receipt.transaction_id))
    {
        return;
    }
    for hop in &receipt.mandate_path {
        *state.spent.entry(hop.name.clone()).or_default() += receipt.amount;
    }
}

fn normalize(id: &str) -> String {
    id.replacen('@', "-", 1).replace('.', "-")
}

#[cfg(test)]
mod tests {
    use meter::{MandateHop, Usage};

    use super::*;

    fn receipt(tx: &str, amount: u64, asset: &str) -> Receipt {
        Receipt {
            kind: "x402.hedera.settlement.v1".into(),
            provider: "p".into(),
            quote_id: "q".into(),
            payer: "0.0.1".into(),
            pay_to: "0.0.2".into(),
            amount,
            asset: asset.into(),
            network: "hedera:testnet".into(),
            transaction_id: tx.into(),
            usage: Usage {
                input_tokens: 1,
                output_tokens: 1,
            },
            settled_at: String::new(),
            mandate_path: ["root", "agent.root", "sub.agent.root"]
                .iter()
                .map(|name| MandateHop {
                    name: (*name).into(),
                    budget: 0,
                    expires_at: String::new(),
                })
                .collect(),
            service: None,
            resource: None,
        }
    }

    #[tokio::test]
    async fn a_receipt_counts_once_against_every_node_on_its_path() {
        let ledger = SpendLedger::new("http://unused", None, "0.0.429274");
        ledger.record(&receipt("0.0.9@1.2", 300, "0.0.429274")).await;
        ledger.record(&receipt("0.0.9-1-2", 300, "0.0.429274")).await;
        let spent = ledger.spent().await;
        assert_eq!(spent.get("root"), Some(&300));
        assert_eq!(spent.get("sub.agent.root"), Some(&300));
    }

    #[tokio::test]
    async fn receipts_in_another_asset_never_count() {
        let ledger = SpendLedger::new("http://unused", None, "0.0.429274");
        ledger.record(&receipt("0.0.9@1.3", 5_000_000, "0.0.0")).await;
        assert!(ledger.spent().await.is_empty());
    }
}
