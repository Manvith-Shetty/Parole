use std::collections::HashMap;
use std::str::FromStr;
use std::sync::{Arc, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use base64::prelude::{BASE64_STANDARD, Engine as _};
use common::utils::get_from_env_unsafe;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use tokio::sync::mpsc;

use super::{Runner, accounts, autopilot, discover, taint};

pub(crate) const RELEASE_KIND: &str = "parole.release.v1";
const DEFAULT_RELEASE_SECS: u64 = 900;
const CATCH_UP_SECS: u64 = 86_400;
const POLL_EVERY: Duration = Duration::from_secs(10);
const PAGE: usize = 100;
const BOOK_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_INNER_BYTES: usize = 1024;
const MAX_MEMO_BYTES: usize = 100;
const READ_ATTEMPTS: u32 = 3;
const DELETE_ATTEMPTS: u32 = 3;
const HOLD_LIMIT: Duration = Duration::from_secs(600);
const CLOCK_SKEW_SECS: i64 = 5;
const RETRY_FIRST: Duration = Duration::from_secs(30);
const RETRY_MAX: Duration = Duration::from_secs(600);
const MAX_RETRIES_KEPT: usize = 200;
const REBOOK_BECAUSE: &str = "still holds untrusted text, new parole date";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pending {
    pub schedule_id: String,
    pub release_id: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub(crate) struct ReleaseFields {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release_schedule: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release_id: Option<String>,
}

impl ReleaseFields {
    pub(crate) fn merge_into(&self, message: &mut Value) {
        if let (Some(target), Ok(Value::Object(fields))) = (message.as_object_mut(), serde_json::to_value(self)) {
            target.extend(fields);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Booked {
    pub schedule_id: String,
    pub release_id: String,
    pub release_at: String,
}

impl Booked {
    fn fields(&self) -> ReleaseFields {
        ReleaseFields {
            release_at: Some(self.release_at.clone()),
            release_schedule: Some(self.schedule_id.clone()),
            release_id: Some(self.release_id.clone()),
        }
    }

    fn pending(&self) -> Pending {
        Pending { schedule_id: self.schedule_id.clone(), release_id: self.release_id.clone() }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct Release {
    pub agent: String,
    pub reason: String,
    pub release_id: String,
    pub scheduled_at: String,
    pub release_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Seen {
    Release(Release),
    Quarantined { agent: String, release_id: Option<String>, schedule: Option<String> },
    Cleared { agent: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Decision {
    Release,
    Rebook,
    Ignore(&'static str),
}

#[derive(Debug, Deserialize)]
pub(crate) struct TopicMessage {
    pub consensus_timestamp: String,
    pub message: String,
    #[serde(default)]
    pub payer_account_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TopicPage {
    #[serde(default)]
    messages: Vec<TopicMessage>,
}

#[derive(Default)]
struct Ledger {
    latest: HashMap<String, String>,
    schedules: HashMap<String, String>,
}

impl Ledger {
    fn note(&mut self, seen: &Seen) {
        match seen {
            Seen::Quarantined { agent, release_id, schedule } => {
                self.latest.insert(agent.clone(), release_id.clone().unwrap_or_default());
                if let (Some(id), Some(schedule)) = (release_id, schedule) {
                    if self.schedules.len() > 1_000 {
                        self.schedules.clear();
                    }
                    self.schedules.insert(id.clone(), schedule.clone());
                }
            }
            Seen::Cleared { agent } => {
                self.latest.remove(agent);
            }
            Seen::Release(_) => {}
        }
    }

    fn latest(&self, agent: &str) -> Option<&str> {
        self.latest.get(agent).map(String::as_str).filter(|id| !id.is_empty())
    }
}

#[derive(Debug, Clone, Default)]
struct AgentState {
    generation: u64,
    pending: Option<Pending>,
    held_until: Option<Instant>,
}

pub(crate) struct Change {
    generation: u64,
    old: Option<Pending>,
}

enum Job {
    Wrote { generation: u64, written: taint::Written, because: String, honoured: Option<String> },
    Announce(Value),
}

pub(crate) struct Paroles {
    secs: Option<u64>,
    explorer: &'static str,
    agents: std::sync::Mutex<HashMap<String, AgentState>>,
    gates: std::sync::Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    queues: std::sync::Mutex<HashMap<String, mpsc::UnboundedSender<Job>>>,
}

impl Paroles {
    pub(crate) fn from_env(network: &str) -> Self {
        let raw = get_from_env_unsafe::<String>("PAROLE_RELEASE_SECS").ok();
        Self {
            secs: release_secs(raw.as_deref()),
            explorer: if network.contains("mainnet") { "mainnet" } else { "testnet" },
            agents: std::sync::Mutex::new(HashMap::new()),
            gates: std::sync::Mutex::new(HashMap::new()),
            queues: std::sync::Mutex::new(HashMap::new()),
        }
    }

    fn agents(&self) -> MutexGuard<'_, HashMap<String, AgentState>> {
        self.agents.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn gate(&self, agent: &str) -> Arc<tokio::sync::Mutex<()>> {
        Arc::clone(self.gates.lock().unwrap_or_else(PoisonError::into_inner).entry(agent.to_owned()).or_default())
    }

    pub(crate) fn wrote(&self, agent: &str, quarantined: bool, hold: bool) -> Change {
        let mut agents = self.agents();
        let state = agents.entry(agent.to_owned()).or_default();
        state.generation += 1;
        if !quarantined {
            state.held_until = None;
        } else if hold {
            state.held_until = Instant::now().checked_add(HOLD_LIMIT);
        }
        Change { generation: state.generation, old: state.pending.take() }
    }

    fn snapshot(&self, agent: &str) -> Option<AgentState> {
        self.agents().get(agent).cloned()
    }

    fn generation(&self, agent: &str) -> u64 {
        self.agents().get(agent).map_or(0, |s| s.generation)
    }

    fn store(&self, agent: &str, generation: u64, pending: Pending) -> bool {
        let mut agents = self.agents();
        let state = agents.entry(agent.to_owned()).or_default();
        if state.generation != generation {
            return false;
        }
        state.pending = Some(pending);
        true
    }

    fn holds(&self, agent: &str) -> bool {
        self.agents()
            .get(agent)
            .and_then(|s| s.held_until)
            .is_some_and(|until| until > Instant::now())
    }

    fn link(&self, schedule: &str) -> String {
        format!("https://hashscan.io/{}/schedule/{schedule}", self.explorer)
    }
}

pub(crate) fn release_secs(raw: Option<&str>) -> Option<u64> {
    match raw.map(str::trim).filter(|r| !r.is_empty()) {
        None => Some(DEFAULT_RELEASE_SECS),
        Some(raw) => raw.parse::<u64>().map_or(Some(DEFAULT_RELEASE_SECS), |secs| (secs > 0).then_some(secs)),
    }
}

pub(crate) fn release_message(agent: &str, reason: &str, release_id: &str, scheduled_at: &str, release_at: &str) -> Value {
    json!({
        "kind": RELEASE_KIND,
        "agent": agent,
        "reason": reason,
        "release_id": release_id,
        "scheduled_at": scheduled_at,
        "release_at": release_at,
    })
}

pub(crate) fn decide(release: &Release, current: &str, held: bool, latest: Option<&str>) -> Decision {
    let current = current.trim();
    if current.is_empty() || current == "0" {
        return Decision::Ignore("already cleared");
    }
    if latest != Some(release.release_id.as_str()) {
        return Decision::Ignore("not the newest parole date for this agent");
    }
    if current != release.reason.trim() {
        return Decision::Ignore("quarantined again for another reason");
    }
    if held { Decision::Rebook } else { Decision::Release }
}

pub(crate) fn fired_on_time(release_at: &str, consensus_timestamp: &str) -> bool {
    let Ok(at) = OffsetDateTime::parse(release_at, &Rfc3339) else {
        return false;
    };
    let Some(secs) = consensus_timestamp.split('.').next().and_then(|s| s.parse::<i64>().ok()) else {
        return false;
    };
    secs >= at.unix_timestamp() - CLOCK_SKEW_SECS
}

pub(crate) fn verdict(transactions: &Value, schedule: &Value, payer: &str) -> anyhow::Result<bool> {
    let Some(tx) = transactions.get("transactions").and_then(Value::as_array).and_then(|t| t.first()) else {
        anyhow::bail!("the mirror node has no transaction at that time yet");
    };
    match tx.get("scheduled").and_then(Value::as_bool) {
        Some(true) => {}
        Some(false) => return Ok(false),
        None => anyhow::bail!("the mirror node did not say whether the transaction was scheduled"),
    }
    match schedule.get("creator_account_id").and_then(Value::as_str) {
        Some(creator) if creator == payer => {}
        Some(_) => return Ok(false),
        None => anyhow::bail!("the mirror node did not name the schedule's creator"),
    }
    anyhow::ensure!(
        schedule.get("executed_timestamp").and_then(Value::as_str).is_some(),
        "the mirror node has not marked the schedule executed yet"
    );
    Ok(true)
}

fn decode_one(message: &TopicMessage, payer: Option<&str>) -> Option<Seen> {
    if payer.is_some_and(|p| message.payer_account_id.as_deref() != Some(p)) {
        return None;
    }
    let bytes = BASE64_STANDARD.decode(message.message.trim()).ok()?;
    let value = serde_json::from_slice::<Value>(&bytes).ok()?;
    classify(&value)
}

fn classify(value: &Value) -> Option<Seen> {
    let text = |key: &str| value.get(key).and_then(Value::as_str).map(ToOwned::to_owned);
    match value.get("kind").and_then(Value::as_str)? {
        RELEASE_KIND => serde_json::from_value::<Release>(value.clone()).ok().map(Seen::Release),
        taint::QUARANTINE_KIND => {
            let agent = text("agent")?;
            if value.get("quarantined").and_then(Value::as_bool)? {
                Some(Seen::Quarantined { agent, release_id: text("release_id"), schedule: text("release_schedule") })
            } else {
                Some(Seen::Cleared { agent })
            }
        }
        _ => None,
    }
}

pub(crate) fn start_cursor(now_secs: u64, release_secs: u64) -> String {
    format!("{}.000000000", now_secs.saturating_sub(release_secs + CATCH_UP_SECS))
}

fn rfc3339(at: OffsetDateTime) -> String {
    at.format(&Rfc3339).unwrap_or_default()
}

fn nonce() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("{:012x}", (nanos as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 16)
}

fn memo(agent: &str) -> String {
    let mut memo = format!("Parole release for {agent}");
    while memo.len() > MAX_MEMO_BYTES {
        memo.pop();
    }
    memo
}

fn fits_one_chunk(body: &str) -> bool {
    body.len() < MAX_INNER_BYTES
}

fn ready(runner: &Runner) -> bool {
    runner.paroles.secs.is_some()
        && matches!(runner.watcher.mode(), "ens" | "mock")
        && runner.topic_id.is_some()
        && runner.hedera.ready_account().is_some()
}

pub(crate) fn release_schedule(
    topic: hedera::TopicId,
    body: String,
    at: OffsetDateTime,
    payer: hedera::AccountId,
    admin: hedera::PublicKey,
    agent: &str,
) -> hedera::ScheduleCreateTransaction {
    let mut inner = hedera::TopicMessageSubmitTransaction::new();
    inner.topic_id(topic).message(body);
    let mut schedule = hedera::ScheduleCreateTransaction::new();
    schedule
        .scheduled_transaction(inner)
        .expiration_time(at)
        .wait_for_expiry(true)
        .payer_account_id(payer)
        .admin_key(admin)
        .schedule_memo(memo(agent));
    schedule
}

pub(crate) async fn book(runner: &Runner, agent: &str, reason: &str) -> anyhow::Result<Booked> {
    let secs = runner.paroles.secs.ok_or_else(|| anyhow::anyhow!("PAROLE_RELEASE_SECS is 0"))?;
    let topic = hedera::TopicId::from_str(runner.topic_id.as_deref().unwrap_or_default())?;
    let account = runner.hedera.ready_account().ok_or_else(|| anyhow::anyhow!(runner.hedera.not_ready_message()))?;
    let client = runner.hedera.client().ok_or_else(|| anyhow::anyhow!("no Hedera account yet"))?;
    let now = OffsetDateTime::now_utc().replace_nanosecond(0)?;
    let at = now
        .checked_add(time::Duration::seconds(i64::try_from(secs)?))
        .ok_or_else(|| anyhow::anyhow!("PAROLE_RELEASE_SECS {secs} is too far ahead"))?;
    let release_id = nonce();
    let release_at = rfc3339(at);
    let body = release_message(agent, reason, &release_id, &rfc3339(now), &release_at).to_string();
    anyhow::ensure!(
        fits_one_chunk(&body),
        "the release message is {} bytes; a scheduled topic message must be under {MAX_INNER_BYTES} bytes to fit one chunk",
        body.len()
    );
    let mut schedule = release_schedule(topic, body, at, account, runner.hedera.private_key().public_key(), agent);
    let receipt = schedule.execute(&client).await?.get_receipt(&client).await?;
    let schedule_id = receipt
        .schedule_id
        .ok_or_else(|| anyhow::anyhow!("the schedule receipt carried no schedule id"))?
        .to_string();
    tracing::info!(agent, %schedule_id, release_at, url = %runner.paroles.link(&schedule_id), "parole date booked");
    Ok(Booked { schedule_id, release_id, release_at })
}

pub(crate) fn spawn_delete(runner: &Runner, schedule: String) {
    let Some(client) = runner.hedera.ready_account().and_then(|_| runner.hedera.client()) else {
        tracing::warn!(%schedule, "parole date not cancelled: {}", runner.hedera.not_ready_message());
        return;
    };
    let url = runner.paroles.link(&schedule);
    tokio::spawn(async move {
        let mut wait = Duration::from_secs(2);
        for attempt in 1..=DELETE_ATTEMPTS {
            let outcome = async {
                let id = hedera::ScheduleId::from_str(&schedule)?;
                hedera::ScheduleDeleteTransaction::new()
                    .schedule_id(id)
                    .execute(&client)
                    .await?
                    .get_receipt(&client)
                    .await?;
                anyhow::Ok(())
            }
            .await;
            match outcome {
                Ok(()) => {
                    tracing::info!(%schedule, %url, "parole date cancelled");
                    return;
                }
                Err(error) if attempt == DELETE_ATTEMPTS => {
                    tracing::warn!(%schedule, %error, "parole date not cancelled; its release will post and be ignored");
                }
                Err(_) => {
                    tokio::time::sleep(wait).await;
                    wait *= 2;
                }
            }
        }
    });
}

pub(crate) fn after_write(runner: &Arc<Runner>, written: &taint::Written, because: &str, change: Change, honoured: Option<&str>) {
    accounts::after_quarantine(runner, &written.name, written.reason.is_some());
    if let Some(old) = change.old.filter(|old| honoured != Some(old.schedule_id.as_str())) {
        spawn_delete(runner, old.schedule_id);
    }
    enqueue(
        runner,
        &written.name,
        Job::Wrote {
            generation: change.generation,
            written: written.clone(),
            because: because.to_owned(),
            honoured: honoured.map(ToOwned::to_owned),
        },
    );
}

fn enqueue(runner: &Arc<Runner>, agent: &str, job: Job) {
    let mut queues = runner.paroles.queues.lock().unwrap_or_else(PoisonError::into_inner);
    let job = match queues.get(agent) {
        Some(tx) => match tx.send(job) {
            Ok(()) => return,
            Err(mpsc::error::SendError(job)) => job,
        },
        None => job,
    };
    let (tx, rx) = mpsc::unbounded_channel();
    if tx.send(job).is_ok() {
        queues.insert(agent.to_owned(), tx);
        tokio::spawn(work(Arc::clone(runner), rx));
    }
}

async fn work(runner: Arc<Runner>, mut jobs: mpsc::UnboundedReceiver<Job>) {
    while let Some(job) = jobs.recv().await {
        let message = match job {
            Job::Announce(message) => message,
            Job::Wrote { generation, written, because, honoured } => {
                let fields = match &written.reason {
                    None => ReleaseFields { release_schedule: honoured, ..ReleaseFields::default() },
                    Some(reason) => match book_for(&runner, &written.name, reason, generation).await {
                        Ok(Some(booked)) => booked.fields(),
                        Ok(None) => ReleaseFields::default(),
                        Err(error) => {
                            tracing::warn!(agent = %written.name, error = %format!("{error:#}"), "no parole date booked; the quarantine stands without one");
                            ReleaseFields::default()
                        }
                    },
                };
                taint::audit_message(&written, &because, runner.watcher.mode(), &fields)
            }
        };
        taint::submit(&runner, message).await;
    }
}

async fn book_for(runner: &Runner, agent: &str, reason: &str, generation: u64) -> anyhow::Result<Option<Booked>> {
    if !ready(runner) || runner.paroles.generation(agent) != generation {
        return Ok(None);
    }
    let booked = tokio::time::timeout(BOOK_TIMEOUT, book(runner, agent, reason))
        .await
        .map_err(|_| anyhow::anyhow!("Hedera took longer than {} s", BOOK_TIMEOUT.as_secs()))??;
    if runner.paroles.store(agent, generation, booked.pending()) {
        return Ok(Some(booked));
    }
    tracing::info!(agent, schedule = %booked.schedule_id, "parole date dropped: the quarantine changed while it was booked");
    spawn_delete(runner, booked.schedule_id);
    Ok(None)
}

struct Fired {
    release: Release,
    consensus: String,
    attempts: u32,
    next_try: Instant,
}

struct Watch {
    cursor: String,
    ledger: Ledger,
    retries: Vec<Fired>,
}

pub(crate) fn spawn(runner: Arc<Runner>) {
    let Some(secs) = runner.paroles.secs else {
        tracing::info!("parole dates off: PAROLE_RELEASE_SECS is 0");
        return;
    };
    if !matches!(runner.watcher.mode(), "ens" | "mock") {
        tracing::info!(mode = runner.watcher.mode(), "parole dates off: QUARANTINE_MODE is not ens or mock");
        return;
    }
    let Some(topic) = runner.topic_id.clone() else {
        tracing::info!("parole dates off: no HCS_TOPIC_ID");
        return;
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut watch = Watch { cursor: start_cursor(now, secs), ledger: Ledger::default(), retries: Vec::new() };
    tracing::info!(secs, %topic, "parole dates on: quarantines get a Hedera scheduled release");
    tokio::spawn(async move {
        let http = reqwest::Client::new();
        let mut waiting_logged = false;
        loop {
            tokio::time::sleep(POLL_EVERY).await;
            let Some(payer) = runner.hedera.ready_account().map(|a| a.to_string()) else {
                if !waiting_logged {
                    tracing::info!("parole dates wait for the Hedera wallet: {}", runner.hedera.not_ready_message());
                    waiting_logged = true;
                }
                continue;
            };
            if let Err(error) = poll(&runner, &http, &topic, &payer, &mut watch).await {
                tracing::warn!(error = %format!("{error:#}"), "parole release watcher could not read the topic");
            }
        }
    });
}

async fn poll(runner: &Arc<Runner>, http: &reqwest::Client, topic: &str, payer: &str, watch: &mut Watch) -> anyhow::Result<()> {
    let mut fired = Vec::new();
    let read = read_new(runner, http, topic, payer, watch, &mut fired).await;
    let now = Instant::now();
    let (due, waiting): (Vec<Fired>, Vec<Fired>) = std::mem::take(&mut watch.retries).into_iter().partition(|f| f.next_try <= now);
    watch.retries = waiting;
    for mut f in due.into_iter().chain(fired) {
        if let Err(error) = honour(runner, http, payer, &watch.ledger, &f).await {
            f.attempts += 1;
            let wait = RETRY_FIRST.saturating_mul(1 << f.attempts.min(6).saturating_sub(1)).min(RETRY_MAX);
            tracing::warn!(
                agent = %f.release.agent,
                release_id = %f.release.release_id,
                attempts = f.attempts,
                retry_in_secs = wait.as_secs(),
                error = %format!("{error:#}"),
                "parole release not handled yet; will retry"
            );
            f.next_try = Instant::now() + wait;
            watch.retries.push(f);
        }
    }
    if watch.retries.len() > MAX_RETRIES_KEPT {
        let extra = watch.retries.len() - MAX_RETRIES_KEPT;
        watch.retries.drain(..extra);
    }
    read
}

async fn read_new(
    runner: &Runner,
    http: &reqwest::Client,
    topic: &str,
    payer: &str,
    watch: &mut Watch,
    fired: &mut Vec<Fired>,
) -> anyhow::Result<()> {
    loop {
        let url = format!(
            "{}/api/v1/topics/{topic}/messages?timestamp=gt:{}&order=asc&limit={PAGE}",
            runner.mirror_url, watch.cursor
        );
        let page: TopicPage = http
            .get(url)
            .timeout(Duration::from_secs(10))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        for message in &page.messages {
            if let Some(seen) = decode_one(message, Some(payer)) {
                watch.ledger.note(&seen);
                if let Seen::Release(release) = seen {
                    fired.push(Fired {
                        release,
                        consensus: message.consensus_timestamp.clone(),
                        attempts: 0,
                        next_try: Instant::now(),
                    });
                }
            }
            watch.cursor.clone_from(&message.consensus_timestamp);
        }
        if page.messages.len() < PAGE {
            return Ok(());
        }
    }
}

async fn mirror_json(http: &reqwest::Client, url: String) -> anyhow::Result<Value> {
    Ok(http.get(url).timeout(Duration::from_secs(10)).send().await?.error_for_status()?.json().await?)
}

async fn confirm(runner: &Runner, http: &reqwest::Client, payer: &str, schedule: &str, consensus: &str) -> anyhow::Result<bool> {
    let base = runner.mirror_url.trim_end_matches('/');
    let transactions = mirror_json(http, format!("{base}/api/v1/transactions?timestamp={consensus}")).await?;
    let record = mirror_json(http, format!("{base}/api/v1/schedules/{schedule}")).await?;
    verdict(&transactions, &record, payer)
}

async fn current(runner: &Runner, agent: &str) -> anyhow::Result<String> {
    let providers: Vec<String> = if runner.watcher.mode() == "mock" {
        discover(runner).await.into_iter().map(|d| d.base_url).collect()
    } else {
        Vec::new()
    };
    let mut wait = Duration::from_secs(2);
    let mut attempt = 1;
    loop {
        match runner.watcher.get(agent, &providers).await {
            Ok(value) => return Ok(value),
            Err(error) if attempt >= READ_ATTEMPTS => return Err(error),
            Err(_) => {
                tokio::time::sleep(wait).await;
                wait *= 2;
                attempt += 1;
            }
        }
    }
}

fn ignore(release: &Release, why: &str) {
    tracing::debug!(agent = %release.agent, release_id = %release.release_id, why, "parole release ignored");
}

async fn honour(runner: &Arc<Runner>, http: &reqwest::Client, payer: &str, ledger: &Ledger, fired: &Fired) -> anyhow::Result<()> {
    let release = &fired.release;
    let agent = release.agent.as_str();
    let state = runner.paroles.snapshot(agent);
    let generation = state.as_ref().map_or(0, |s| s.generation);
    let pending = state.as_ref().and_then(|s| s.pending.clone());
    let latest = match &state {
        Some(_) => pending.as_ref().map(|p| p.release_id.clone()),
        None => ledger.latest(agent).map(ToOwned::to_owned),
    };
    if latest.as_deref() != Some(release.release_id.as_str()) {
        ignore(release, "not the newest parole date for this agent");
        return Ok(());
    }
    if !fired_on_time(&release.release_at, &fired.consensus) {
        ignore(release, "posted before its parole date");
        return Ok(());
    }
    let Some(schedule) = pending
        .filter(|p| p.release_id == release.release_id)
        .map(|p| p.schedule_id)
        .or_else(|| ledger.schedules.get(&release.release_id).cloned())
    else {
        ignore(release, "no known Hedera schedule for this release");
        return Ok(());
    };
    if !confirm(runner, http, payer, &schedule, &fired.consensus)
        .await
        .map_err(|e| anyhow::anyhow!("checking schedule {schedule} on the mirror node: {e:#}"))?
    {
        tracing::warn!(agent, %schedule, release_id = %release.release_id, "parole release ignored: it was not posted by this runner's schedule");
        return Ok(());
    }
    let current = current(runner, agent)
        .await
        .map_err(|e| anyhow::anyhow!("reading {agent}'s quarantine for release {}: {e:#}", release.release_id))?;
    let held = autopilot::holds(runner, agent) || runner.paroles.holds(agent);
    match decide(release, &current, held, latest.as_deref()) {
        Decision::Ignore(why) => ignore(release, why),
        Decision::Rebook => match book_for(runner, agent, &release.reason, generation).await {
            Ok(Some(booked)) => {
                let written = taint::Written { name: agent.to_owned(), reason: Some(release.reason.clone()), proof: "record unchanged".into() };
                enqueue(
                    runner,
                    agent,
                    Job::Announce(taint::audit_message(&written, REBOOK_BECAUSE, runner.watcher.mode(), &booked.fields())),
                );
            }
            Ok(None) => ignore(release, "the quarantine changed before a new date was booked"),
            Err(error) => anyhow::bail!("{agent} still holds untrusted text but no new parole date was booked: {error:#}"),
        },
        Decision::Release => {
            let because = format!("parole date reached (Hedera schedule {schedule})");
            let gate = runner.paroles.gate(agent);
            let guard = gate.lock().await;
            if runner.paroles.generation(agent) != generation {
                ignore(release, "the quarantine changed while the release was checked");
                return Ok(());
            }
            let written = taint::set(runner, agent, None)
                .await
                .map_err(|e| anyhow::anyhow!("parole date reached but {agent}'s quarantine could not be cleared: {e:#}"))?;
            let change = runner.paroles.wrote(agent, false, false);
            after_write(runner, &written, &because, change, Some(&schedule));
            drop(guard);
            tracing::info!(agent, because, "parole date reached, quarantine cleared");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Map;

    fn audit_fields(message: &Value) -> Map<String, Value> {
        ["release_at", "release_schedule", "release_id"]
            .into_iter()
            .filter_map(|k| message.get(k).map(|v| (k.to_owned(), v.clone())))
            .collect()
    }

    fn release(reason: &str, id: &str) -> Release {
        Release {
            agent: "sub.agent.root".into(),
            reason: reason.into(),
            release_id: id.into(),
            scheduled_at: "2026-12-06T10:00:00Z".into(),
            release_at: "2026-12-06T10:15:00Z".into(),
        }
    }

    fn mirror(value: &Value, payer: &str) -> TopicMessage {
        TopicMessage {
            consensus_timestamp: "1765015200.000000001".into(),
            message: BASE64_STANDARD.encode(value.to_string()),
            payer_account_id: Some(payer.into()),
        }
    }

    fn decode(messages: &[TopicMessage], payer: Option<&str>) -> Vec<Seen> {
        messages.iter().filter_map(|m| decode_one(m, payer)).collect()
    }

    fn paroles() -> Paroles {
        Paroles {
            secs: Some(900),
            explorer: "testnet",
            agents: std::sync::Mutex::new(HashMap::new()),
            gates: std::sync::Mutex::new(HashMap::new()),
            queues: std::sync::Mutex::new(HashMap::new()),
        }
    }

    fn pending(id: &str, schedule: &str) -> Pending {
        Pending { schedule_id: schedule.into(), release_id: id.into() }
    }

    fn quarantined(id: &str, schedule: &str) -> Seen {
        Seen::Quarantined { agent: "sub.agent.root".into(), release_id: Some(id.into()), schedule: Some(schedule.into()) }
    }

    #[test]
    fn the_release_message_has_the_contract_shape() {
        let m = release_message("sub.agent.root", "logs:api#1234abcd", "a1b2c3", "2026-12-06T10:00:00Z", "2026-12-06T10:15:00Z");
        assert_eq!(m["kind"], RELEASE_KIND);
        assert_eq!(m["agent"], "sub.agent.root");
        assert_eq!(m["reason"], "logs:api#1234abcd");
        assert_eq!(m["release_id"], "a1b2c3");
        assert_eq!(m["scheduled_at"], "2026-12-06T10:00:00Z");
        assert_eq!(m["release_at"], "2026-12-06T10:15:00Z");
        assert_eq!(m.as_object().map(Map::len), Some(6));
        let parsed: Release = serde_json::from_value(m).unwrap();
        assert_eq!(parsed, release("logs:api#1234abcd", "a1b2c3"));
    }

    #[test]
    fn a_long_reason_still_fits_one_chunk() {
        let reason = "plan from logs:api#1234abcd,logs:web#5678ef01,logs:db#9abcdef0";
        let body = release_message(&"a".repeat(255), reason, &nonce(), "2026-12-06T10:00:00Z", "2026-12-06T10:15:00Z").to_string();
        assert!(fits_one_chunk(&body), "{}", body.len());
        assert!(fits_one_chunk(&"x".repeat(1023)));
        assert!(!fits_one_chunk(&"x".repeat(1024)));
        assert!(memo(&"a".repeat(255)).len() <= MAX_MEMO_BYTES);
        assert_eq!(memo("sub.agent.root"), "Parole release for sub.agent.root");
    }

    #[test]
    fn the_quarantine_message_carries_the_release_fields() {
        let written = taint::Written { name: "sub.agent.root".into(), reason: Some("logs:api#1234abcd".into()), proof: "0xabc".into() };
        let booked = Booked { schedule_id: "0.0.12345".into(), release_id: "a1b2c3".into(), release_at: "2026-12-06T10:15:00Z".into() };
        let m = taint::audit_message(&written, "read untrusted logs", "ens", &booked.fields());
        assert_eq!(m["quarantined"], true);
        assert_eq!(m["release_at"], "2026-12-06T10:15:00Z");
        assert_eq!(m["release_schedule"], "0.0.12345");
        assert_eq!(m["release_id"], "a1b2c3");

        let bare = taint::audit_message(&written, "read untrusted logs", "ens", &ReleaseFields::default());
        assert!(audit_fields(&bare).is_empty());

        let cleared = taint::Written { name: "sub.agent.root".into(), reason: None, proof: "0xdef".into() };
        let honoured = ReleaseFields { release_schedule: Some("0.0.12345".into()), ..ReleaseFields::default() };
        let m = taint::audit_message(&cleared, "parole date reached (Hedera schedule 0.0.12345)", "ens", &honoured);
        assert_eq!(m["quarantined"], false);
        assert_eq!(m["release_schedule"], "0.0.12345");
        assert_eq!(audit_fields(&m).len(), 1);
    }

    #[test]
    fn only_the_newest_date_with_the_same_reason_releases() {
        let r = release("logs:api#1234abcd", "a1");
        assert_eq!(decide(&r, " logs:api#1234abcd ", false, Some("a1")), Decision::Release);
        assert!(matches!(decide(&r, "logs:api#1234abcd", false, None), Decision::Ignore(_)));
        assert!(matches!(decide(&r, "logs:api#1234abcd", false, Some("b2")), Decision::Ignore(_)));
    }

    #[test]
    fn a_changed_reason_is_ignored() {
        let r = release("logs:api#1234abcd", "a1");
        assert!(matches!(decide(&r, "plan from logs:api#1234abcd", false, Some("a1")), Decision::Ignore(_)));
        assert!(matches!(decide(&r, "manual:owner", true, Some("a1")), Decision::Ignore(_)));
    }

    #[test]
    fn an_already_cleared_agent_is_ignored() {
        let r = release("logs:api#1234abcd", "a1");
        assert_eq!(decide(&r, "0", false, Some("a1")), Decision::Ignore("already cleared"));
        assert_eq!(decide(&r, "", true, Some("a1")), Decision::Ignore("already cleared"));
    }

    #[test]
    fn a_held_agent_gets_a_new_date() {
        let r = release("logs:api#1234abcd", "a1");
        assert_eq!(decide(&r, "logs:api#1234abcd", true, Some("a1")), Decision::Rebook);
        assert!(matches!(decide(&r, "logs:api#1234abcd", true, None), Decision::Ignore(_)));
    }

    #[test]
    fn a_failed_booking_leaves_no_date_to_release() {
        let p = paroles();
        let first = p.wrote("sub.agent.root", true, false);
        assert!(p.store("sub.agent.root", first.generation, pending("a1", "0.0.100")));
        let cleared = p.wrote("sub.agent.root", false, false);
        assert_eq!(cleared.old, Some(pending("a1", "0.0.100")));
        let again = p.wrote("sub.agent.root", true, false);
        assert_eq!(again.old, None);
        let state = p.snapshot("sub.agent.root").unwrap();
        assert_eq!(state.pending, None);
        let latest = state.pending.map(|p| p.release_id);
        assert!(matches!(decide(&release("logs:api#1234abcd", "a1"), "logs:api#1234abcd", false, latest.as_deref()), Decision::Ignore(_)));
    }

    #[test]
    fn a_booking_for_an_older_write_is_not_stored() {
        let p = paroles();
        let first = p.wrote("sub.agent.root", true, false);
        let second = p.wrote("sub.agent.root", true, false);
        assert!(!p.store("sub.agent.root", first.generation, pending("a1", "0.0.100")));
        assert!(p.store("sub.agent.root", second.generation, pending("b2", "0.0.200")));
        assert_eq!(p.snapshot("sub.agent.root").unwrap().pending, Some(pending("b2", "0.0.200")));
        assert_eq!(p.generation("other.root"), 0);
    }

    #[test]
    fn a_news_pass_holds_the_agent_until_it_is_cleared() {
        let p = paroles();
        p.wrote("trader.root", true, true);
        assert!(p.holds("trader.root"));
        p.wrote("trader.root", false, false);
        assert!(!p.holds("trader.root"));
        p.wrote("trader.root", true, false);
        assert!(!p.holds("trader.root"));
    }

    #[test]
    fn replay_judges_old_releases_against_the_newest_quarantine() {
        let mut ledger = Ledger::default();
        let backlog = [
            quarantined("a1", "0.0.100"),
            Seen::Release(release("logs:api#1234abcd", "a1")),
            quarantined("b2", "0.0.200"),
        ];
        for seen in &backlog {
            ledger.note(seen);
        }
        let latest = ledger.latest("sub.agent.root");
        assert_eq!(latest, Some("b2"));
        assert!(matches!(decide(&release("logs:api#1234abcd", "a1"), "logs:api#1234abcd", false, latest), Decision::Ignore(_)));
        assert_eq!(decide(&release("logs:api#1234abcd", "b2"), "logs:api#1234abcd", false, latest), Decision::Release);
        assert_eq!(ledger.schedules.get("b2").map(String::as_str), Some("0.0.200"));
    }

    #[test]
    fn a_release_posted_before_its_date_is_refused() {
        let at = "2026-12-06T10:15:00Z";
        let due = OffsetDateTime::parse(at, &Rfc3339).unwrap().unix_timestamp();
        assert!(!fired_on_time(at, &format!("{}.000000001", due - 900)));
        assert!(!fired_on_time(at, &format!("{}.999999999", due - 6)));
        assert!(fired_on_time(at, &format!("{}.000000000", due - 5)));
        assert!(fired_on_time(at, &format!("{}.123456789", due + 1)));
        assert!(!fired_on_time("soon", "1765015200.0"));
        assert!(!fired_on_time(at, "not a time"));
    }

    #[test]
    fn only_this_runners_executed_schedule_counts() {
        let scheduled = json!({ "transactions": [{ "scheduled": true }] });
        let direct = json!({ "transactions": [{ "scheduled": false }] });
        let ours = json!({ "creator_account_id": "0.0.777", "executed_timestamp": "1765016100.000000001" });
        let theirs = json!({ "creator_account_id": "0.0.999", "executed_timestamp": "1765016100.000000001" });
        let unexecuted = json!({ "creator_account_id": "0.0.777", "executed_timestamp": null });
        assert!(verdict(&scheduled, &ours, "0.0.777").unwrap());
        assert!(!verdict(&direct, &ours, "0.0.777").unwrap());
        assert!(!verdict(&scheduled, &theirs, "0.0.777").unwrap());
        assert!(verdict(&json!({ "transactions": [] }), &ours, "0.0.777").is_err());
        assert!(verdict(&json!({ "transactions": [{}] }), &ours, "0.0.777").is_err());
        assert!(verdict(&scheduled, &unexecuted, "0.0.777").is_err());
        assert!(verdict(&scheduled, &json!({}), "0.0.777").is_err());
    }

    #[test]
    fn mirror_messages_decode_and_other_kinds_are_dropped() {
        let payer = "0.0.777";
        let wanted = release_message("sub.agent.root", "logs:api#1234abcd", "a1", "2026-12-06T10:00:00Z", "2026-12-06T10:15:00Z");
        let booked = json!({ "kind": taint::QUARANTINE_KIND, "agent": "sub.agent.root", "quarantined": true, "release_id": "a1", "release_schedule": "0.0.12345" });
        let cleared = json!({ "kind": taint::QUARANTINE_KIND, "agent": "agent.root", "quarantined": false });
        let receipt = json!({ "kind": "parole.receipt.v1", "agent": "sub.agent.root" });
        let messages = vec![
            mirror(&wanted, payer),
            mirror(&receipt, payer),
            TopicMessage { consensus_timestamp: "1.2".into(), message: "not base64 !!".into(), payer_account_id: Some(payer.into()) },
            TopicMessage { consensus_timestamp: "1.3".into(), message: BASE64_STANDARD.encode("not json"), payer_account_id: Some(payer.into()) },
            mirror(&wanted, "0.0.999"),
            mirror(&booked, payer),
            mirror(&cleared, payer),
        ];
        let seen = decode(&messages, Some(payer));
        assert_eq!(seen.len(), 3);
        assert_eq!(seen[0], Seen::Release(release("logs:api#1234abcd", "a1")));
        assert_eq!(seen[1], quarantined("a1", "0.0.12345"));
        assert_eq!(seen[2], Seen::Cleared { agent: "agent.root".into() });
        assert_eq!(decode(&messages, None).len(), 4);

        let mut ledger = Ledger::default();
        for s in &seen {
            ledger.note(s);
        }
        assert_eq!(ledger.latest("sub.agent.root"), Some("a1"));
        assert_eq!(ledger.schedules.get("a1").map(String::as_str), Some("0.0.12345"));
        ledger.note(&Seen::Cleared { agent: "sub.agent.root".into() });
        assert_eq!(ledger.latest("sub.agent.root"), None);
        ledger.note(&Seen::Quarantined { agent: "sub.agent.root".into(), release_id: None, schedule: None });
        assert_eq!(ledger.latest("sub.agent.root"), None);
    }

    #[test]
    fn the_release_schedule_serialises_offline_as_one_chunk() {
        let payer = hedera::AccountId::new(0, 0, 777);
        let key = hedera::PrivateKey::generate_ecdsa().public_key();
        let at = OffsetDateTime::from_unix_timestamp(1_765_016_100).unwrap();
        let body = release_message("sub.agent.root", "logs:api#1234abcd", "a1", "2026-12-06T10:00:00Z", "2026-12-06T10:15:00Z").to_string();
        let mut schedule = release_schedule(hedera::TopicId::new(0, 0, 4242), body, at, payer, key, "sub.agent.root");
        assert!(schedule.get_wait_for_expiry());
        assert_eq!(schedule.get_expiration_time(), Some(at));
        assert_eq!(schedule.get_payer_account_id(), Some(payer));
        assert_eq!(schedule.get_schedule_memo(), Some("Parole release for sub.agent.root"));
        assert!(schedule.get_admin_key().is_some());
        let bytes = schedule
            .node_account_ids([hedera::AccountId::new(0, 0, 3)])
            .transaction_id(hedera::TransactionId::generate(payer))
            .freeze()
            .unwrap()
            .to_bytes()
            .unwrap();
        assert!(!bytes.is_empty());
    }

    #[test]
    fn release_secs_defaults_and_zero_disables() {
        assert_eq!(release_secs(None), Some(900));
        assert_eq!(release_secs(Some("")), Some(900));
        assert_eq!(release_secs(Some(" 120 ")), Some(120));
        assert_eq!(release_secs(Some("0")), None);
        assert_eq!(release_secs(Some("soon")), Some(900));
    }

    #[test]
    fn the_watcher_starts_a_day_back_to_catch_missed_releases() {
        assert_eq!(start_cursor(1_765_015_200, 900), "1764927900.000000000");
        assert_eq!(start_cursor(100, 900), "0.000000000");
    }
}
