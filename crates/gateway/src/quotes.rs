use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use meter::{JobSpec, MandateHop, OpsAction, Usage};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Open,
    Redeemed,
}

#[derive(Debug, Clone)]
pub struct Quote {
    pub prompt: String,
    pub max_output_tokens: u64,
    pub amount: u64,
    pub state: State,
    pub usage: Option<Usage>,
    pub mandate_path: Option<Vec<MandateHop>>,
    pub job: Option<JobSpec>,
    pub resource: Option<String>,
    pub action: Option<OpsAction>,
    issued: Instant,
}

impl Quote {
    #[must_use]
    pub fn is_expired(&self, ttl: Duration) -> bool {
        self.issued.elapsed() > ttl
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RedeemError {
    Unknown,
    Expired,
    AlreadyRedeemed,
}

impl RedeemError {
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::Unknown => "unknown quote id; POST /v1/quote first",
            Self::Expired => "quote expired; request a fresh one",
            Self::AlreadyRedeemed => "quote already redeemed",
        }
    }
}

#[derive(Debug)]
pub struct QuoteStore {
    quotes: Mutex<HashMap<String, Quote>>,
    ttl: Duration,
}

impl QuoteStore {
    #[must_use]
    pub fn new(ttl_secs: u64) -> Self {
        Self {
            quotes: Mutex::new(HashMap::new()),
            ttl: Duration::from_secs(ttl_secs),
        }
    }

    pub fn insert(
        &self,
        id: String,
        prompt: String,
        max_output_tokens: u64,
        amount: u64,
    ) {
        let mut quotes = self.lock();
        quotes.retain(|_, q| !q.is_expired(self.ttl));
        quotes.insert(
            id,
            Quote {
                prompt,
                max_output_tokens,
                amount,
                state: State::Open,
                usage: None,
                mandate_path: None,
                job: None,
                resource: None,
                action: None,
                issued: Instant::now(),
            },
        );
    }

    pub fn insert_job(&self, id: String, job: JobSpec, amount: u64) {
        let mut quotes = self.lock();
        quotes.retain(|_, q| !q.is_expired(self.ttl));
        quotes.insert(
            id,
            Quote {
                prompt: String::new(),
                max_output_tokens: 0,
                amount,
                state: State::Open,
                usage: None,
                mandate_path: None,
                job: Some(job),
                resource: None,
                action: None,
                issued: Instant::now(),
            },
        );
    }

    pub fn insert_action(&self, id: String, action: OpsAction, amount: u64) {
        let mut quotes = self.lock();
        quotes.retain(|_, q| !q.is_expired(self.ttl));
        quotes.insert(
            id,
            Quote {
                prompt: String::new(),
                max_output_tokens: 0,
                amount,
                state: State::Open,
                usage: None,
                mandate_path: None,
                job: None,
                resource: None,
                action: Some(action),
                issued: Instant::now(),
            },
        );
    }

    pub fn record_resource(&self, id: &str, resource: String) {
        if let Some(quote) = self.lock().get_mut(id) {
            quote.resource = Some(resource);
        }
    }

    #[must_use]
    pub fn price_of(&self, id: &str) -> Option<u64> {
        let quotes = self.lock();
        let quote = quotes.get(id)?;
        (quote.state == State::Open && !quote.is_expired(self.ttl)).then_some(quote.amount)
    }

    pub fn redeem(&self, id: &str) -> Result<Quote, RedeemError> {
        let mut quotes = self.lock();
        let quote = quotes.get_mut(id).ok_or(RedeemError::Unknown)?;
        if quote.is_expired(self.ttl) {
            return Err(RedeemError::Expired);
        }
        if quote.state == State::Redeemed {
            return Err(RedeemError::AlreadyRedeemed);
        }
        quote.state = State::Redeemed;
        Ok(quote.clone())
    }

    pub fn record_usage(&self, id: &str, usage: Usage) {
        if let Some(quote) = self.lock().get_mut(id) {
            quote.usage = Some(usage);
        }
    }

    pub fn record_mandate_path(&self, id: &str, path: Vec<MandateHop>) {
        if let Some(quote) = self.lock().get_mut(id) {
            quote.mandate_path = Some(path);
        }
    }

    #[must_use]
    pub fn get(&self, id: &str) -> Option<Quote> {
        self.lock().get(id).cloned()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Quote>> {
        self.quotes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quote_can_only_be_redeemed_once() {
        let store = QuoteStore::new(60);
        store.insert("q1".into(), "hi".into(), 16, 50_000);
        assert_eq!(store.price_of("q1"), Some(50_000));
        assert!(store.redeem("q1").is_ok());
        assert_eq!(store.redeem("q1").unwrap_err(), RedeemError::AlreadyRedeemed);
        assert_eq!(store.price_of("q1"), None, "redeemed quotes stop pricing");
    }

    #[test]
    fn unknown_quotes_are_unpriced_and_unredeemable() {
        let store = QuoteStore::new(60);
        assert_eq!(store.price_of("nope"), None);
        assert_eq!(store.redeem("nope").unwrap_err(), RedeemError::Unknown);
    }
}
