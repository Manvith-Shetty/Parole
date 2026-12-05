use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::prelude::{BASE64_STANDARD, Engine as _};
use mandate::Spent;
use meter::Receipt;
use serde::Deserialize;

const MIN_SYNC_GAP: Duration = Duration::from_millis(1_500);
const MAX_PAGES: usize = 20;
const RATE_WINDOW: Duration = Duration::from_secs(60);
const RESERVATION_TTL: Duration = Duration::from_secs(120);

struct Reservation {
    names: Vec<String>,
    amount: u64,
    at: Instant,
}

#[derive(Default)]
struct State {
    last_sequence: u64,
    seen: HashSet<String>,
    spent: Spent,
    recent: VecDeque<(SystemTime, Vec<String>, u64)>,
    reserved: HashMap<String, Reservation>,
    synced_at: Option<Instant>,
    error: Option<String>,
}

pub struct Usage {
    pub total: Spent,
    pub last_minute: Spent,
}

pub struct SpendLedger {
    mirror_url: String,
    topic_id: Option<String>,
    asset_id: String,
    http: reqwest::Client,
    state: Mutex<State>,
    syncing: tokio::sync::Mutex<()>,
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
    #[serde(default)]
    consensus_timestamp: String,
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
            syncing: tokio::sync::Mutex::new(()),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub async fn usage(&self) -> Usage {
        self.refresh().await;
        let mut state = self.lock();
        prune(&mut state);
        let mut total = state.spent.clone();
        let mut last_minute: Spent = Spent::new();
        for (_, names, amount) in &state.recent {
            for name in names {
                let e = last_minute.entry(name.clone()).or_default();
                *e = e.saturating_add(*amount);
            }
        }
        for r in state.reserved.values() {
            for name in &r.names {
                let t = total.entry(name.clone()).or_default();
                *t = t.saturating_add(r.amount);
                let m = last_minute.entry(name.clone()).or_default();
                *m = m.saturating_add(r.amount);
            }
        }
        Usage { total, last_minute }
    }

    pub async fn spent(&self) -> Spent {
        self.usage().await.total
    }

    pub fn reserve(&self, key: &str, names: Vec<String>, amount: u64) {
        let mut state = self.lock();
        state.reserved.insert(
            key.to_owned(),
            Reservation {
                names,
                amount,
                at: Instant::now(),
            },
        );
    }

    pub fn release(&self, key: &str) {
        self.lock().reserved.remove(key);
    }

    pub async fn error(&self) -> Option<String> {
        self.lock().error.clone()
    }

    pub async fn record(&self, receipt: &Receipt) {
        let mut state = self.lock();
        state.reserved.remove(&receipt.quote_id);
        apply(&mut state, receipt, &self.asset_id, SystemTime::now());
    }

    async fn refresh(&self) {
        let Some(topic) = self.topic_id.clone() else {
            return;
        };
        let Ok(_guard) = self.syncing.try_lock() else {
            return;
        };
        let (due, from) = {
            let state = self.lock();
            (state.synced_at.is_none_or(|at| at.elapsed() >= MIN_SYNC_GAP), state.last_sequence)
        };
        if !due {
            return;
        }
        let fetched = self.fetch(&topic, from).await;
        let mut state = self.lock();
        match fetched {
            Ok(messages) => {
                for (sequence, receipt, at) in messages {
                    state.last_sequence = state.last_sequence.max(sequence);
                    if let Some(receipt) = receipt {
                        apply(&mut state, &receipt, &self.asset_id, at);
                    }
                }
                state.error = None;
            }
            Err(error) => {
                tracing::warn!(%error, "spend ledger could not reach the mirror node; using last known totals");
                state.error = Some(error.to_string());
            }
        }
        state.synced_at = Some(Instant::now());
    }

    async fn fetch(&self, topic: &str, from: u64) -> anyhow::Result<Vec<(u64, Option<Receipt>, SystemTime)>> {
        let mut out = Vec::new();
        let mut url = format!(
            "{}/api/v1/topics/{topic}/messages?sequencenumber=gte:{}&limit=100&order=asc",
            self.mirror_url,
            from + 1
        );
        for _ in 0..MAX_PAGES {
            let page: Page = self.http.get(&url).send().await?.error_for_status()?.json().await?;
            for message in &page.messages {
                let receipt = BASE64_STANDARD
                    .decode(&message.message)
                    .ok()
                    .and_then(|bytes| serde_json::from_slice::<Receipt>(&bytes).ok())
                    .filter(|r| r.kind.contains("settlement"));
                out.push((message.sequence_number, receipt, consensus_time(&message.consensus_timestamp)));
            }
            match page.links.and_then(|l| l.next) {
                Some(next) if !page.messages.is_empty() => url = format!("{}{next}", self.mirror_url),
                _ => break,
            }
        }
        Ok(out)
    }
}

fn consensus_time(raw: &str) -> SystemTime {
    let secs = raw.split('.').next().and_then(|s| s.parse::<u64>().ok());
    secs.map_or_else(SystemTime::now, |s| UNIX_EPOCH + Duration::from_secs(s))
}

fn prune(state: &mut State) {
    let cutoff = SystemTime::now().checked_sub(RATE_WINDOW).unwrap_or(UNIX_EPOCH);
    while state.recent.front().is_some_and(|(at, _, _)| *at < cutoff) {
        state.recent.pop_front();
    }
    state.reserved.retain(|_, r| r.at.elapsed() < RESERVATION_TTL);
}

fn apply(state: &mut State, receipt: &Receipt, asset_id: &str, at: SystemTime) {
    if receipt.asset != asset_id
        || receipt.transaction_id.is_empty()
        || !state.seen.insert(normalize(&receipt.transaction_id))
    {
        return;
    }
    let names: Vec<String> = receipt.mandate_path.iter().map(|hop| hop.name.clone()).collect();
    for name in &names {
        let e = state.spent.entry(name.clone()).or_default();
        *e = e.saturating_add(receipt.amount);
    }
    let cutoff = SystemTime::now().checked_sub(RATE_WINDOW).unwrap_or(UNIX_EPOCH);
    if at >= cutoff {
        let pos = state.recent.partition_point(|(t, _, _)| *t <= at);
        state.recent.insert(pos, (at, names, receipt.amount));
    }
}

fn normalize(id: &str) -> String {
    id.replacen('@', "-", 1).replace('.', "-")
}

#[cfg(test)]
mod tests {
    use meter::{MandateHop, Usage as TokenUsage};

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
            usage: TokenUsage {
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

    #[tokio::test]
    async fn reservations_count_until_the_receipt_arrives() {
        let ledger = SpendLedger::new("http://unused", None, "0.0.429274");
        ledger.reserve("q", vec!["root".into(), "agent.root".into()], 400);
        let usage = ledger.usage().await;
        assert_eq!(usage.total.get("root"), Some(&400));
        assert_eq!(usage.last_minute.get("agent.root"), Some(&400));

        ledger.record(&receipt("0.0.9@1.4", 400, "0.0.429274")).await;
        let usage = ledger.usage().await;
        assert_eq!(usage.total.get("root"), Some(&400), "the reservation turns into the receipt, not on top of it");
    }

    #[tokio::test]
    async fn a_released_reservation_stops_counting() {
        let ledger = SpendLedger::new("http://unused", None, "0.0.429274");
        ledger.reserve("q2", vec!["root".into()], 900);
        ledger.release("q2");
        assert!(ledger.spent().await.is_empty());
    }

    #[tokio::test]
    async fn recent_spend_feeds_the_rate_window() {
        let ledger = SpendLedger::new("http://unused", None, "0.0.429274");
        ledger.record(&receipt("0.0.9@1.5", 70, "0.0.429274")).await;
        let usage = ledger.usage().await;
        assert_eq!(usage.last_minute.get("sub.agent.root"), Some(&70));
    }

    #[test]
    fn consensus_timestamps_parse_to_seconds() {
        let t = consensus_time("1789737862.794880104");
        assert_eq!(t.duration_since(UNIX_EPOCH).unwrap().as_secs(), 1_789_737_862);
    }
}
