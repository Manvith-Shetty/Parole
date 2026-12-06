use std::collections::BTreeMap;
use std::str::FromStr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use agent::client::{Wallet, hashscan_tx};
use common::hedera_wallet::{GeneratedWallet, Status, failed_with};
use common::mirror;
use common::utils::get_from_env_unsafe;
use hedera::{AccountAllowanceApproveTransaction, AccountId, Hbar, PrivateKey, TokenId, TransferTransaction};
use mandate::MandateResolver as _;
use serde_json::{Value, json};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use tokio::sync::{OwnedMutexGuard, mpsc};

use super::{Runner, taint, valid_agent_name};

pub(crate) const ALLOWANCE_KIND: &str = "parole.allowance.v1";
const DEFAULT_HBAR: &str = "2";
const TINYBARS_PER_HBAR: i64 = 100_000_000;
const SWEEP_READY: Duration = Duration::from_secs(120);
const SWEEP_WAITING: Duration = Duration::from_secs(20);
const OPEN_POLLS: u32 = 6;
const OPEN_POLL_GAP: Duration = Duration::from_secs(3);
const RECHECK_BEFORE_FUNDING: Duration = Duration::from_secs(5);
const HINT_TRUST: Duration = Duration::from_secs(90);
const STEP_TIMEOUT: Duration = Duration::from_secs(90);
const SCAN_PAGES: u32 = 20;
const MIRROR_WAIT: Duration = Duration::from_secs(15);
const MIRROR_POLL: Duration = Duration::from_secs(1);
const FLOOR_TRUST: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Regime {
    pub budget: u64,
    pub cap: u64,
    pub quarantined: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Plan {
    pub target: u64,
    pub because: Option<&'static str>,
    pub held_since: Option<u64>,
}

pub(crate) fn mode(raw: Option<&str>) -> anyhow::Result<bool> {
    match raw.map(str::trim).unwrap_or_default().to_ascii_lowercase().as_str() {
        "" | "on" => Ok(true),
        "off" => Ok(false),
        other => anyhow::bail!("PAROLE_AGENT_ACCOUNTS {other:?}: use on or off"),
    }
}

pub(crate) fn tinybars(raw: Option<&str>) -> anyhow::Result<i64> {
    let raw = raw.map(str::trim).filter(|r| !r.is_empty()).unwrap_or(DEFAULT_HBAR);
    let (whole, fraction) = raw.split_once('.').unwrap_or((raw, ""));
    anyhow::ensure!(
        !(whole.is_empty() && fraction.is_empty())
            && fraction.len() <= 8
            && whole.bytes().all(|b| b.is_ascii_digit())
            && fraction.bytes().all(|b| b.is_ascii_digit()),
        "PAROLE_AGENT_HBAR {raw:?}: give an HBAR amount like 2 or 0.5"
    );
    let whole: i64 = if whole.is_empty() { 0 } else { whole.parse()? };
    let fraction: i64 = if fraction.is_empty() { 0 } else { format!("{fraction:0<8}").parse()? };
    let total = whole
        .checked_mul(TINYBARS_PER_HBAR)
        .and_then(|w| w.checked_add(fraction))
        .ok_or_else(|| anyhow::anyhow!("PAROLE_AGENT_HBAR {raw:?} is too large"))?;
    anyhow::ensure!(total > 0, "PAROLE_AGENT_HBAR must be more than 0");
    Ok(total)
}

pub(crate) fn hbar_text(tinybars: i64) -> String {
    let whole = tinybars / TINYBARS_PER_HBAR;
    let fraction = format!("{:08}", tinybars % TINYBARS_PER_HBAR);
    let fraction = fraction.trim_end_matches('0');
    if fraction.is_empty() { whole.to_string() } else { format!("{whole}.{fraction}") }
}

pub(crate) const fn top_up_amount(balance: u64, price: u64) -> u64 {
    price.saturating_sub(balance)
}

const fn differs(ledger: Option<u64>, target: u64) -> bool {
    match ledger {
        Some(left) => left != target,
        None => target > 0,
    }
}

pub(crate) fn plan(previous: Option<Regime>, now: Regime, pulled: u64, held_since: Option<u64>, ledger: Option<u64>) -> Plan {
    let left = now.budget.saturating_sub(pulled);
    if !now.quarantined {
        let because = match (previous, ledger) {
            (Some(before), _) if before.quarantined => Some("cleared"),
            (Some(before), ledger) => (before != now || (ledger.is_none() && left > 0)).then_some("budget changed"),
            (None, None) if pulled == 0 => Some("opened"),
            (None, ledger) => differs(ledger, left).then_some("budget changed"),
        };
        return Plan { target: left, because, held_since: None };
    }
    match (previous, held_since) {
        (Some(before), _) if !before.quarantined => {
            Plan { target: now.cap.min(left), because: Some("quarantined"), held_since: Some(pulled) }
        }
        (Some(_), Some(since)) => {
            let target = now.cap.saturating_sub(pulled.saturating_sub(since)).min(left);
            Plan { target, because: differs(ledger, target).then_some("budget changed"), held_since: Some(since) }
        }
        _ => {
            let fresh = now.cap.min(left);
            let (target, because) = match ledger {
                Some(on_ledger) if on_ledger <= fresh => (on_ledger, None),
                Some(_) => (fresh, Some("quarantined")),
                None if pulled == 0 && previous.is_none() => (fresh, Some("opened")),
                None => (0, None),
            };
            Plan { target, because, held_since: Some(pulled.saturating_sub(now.cap.saturating_sub(target))) }
        }
    }
}

pub(crate) fn spendable(shown: u64, floor: Option<(u64, Instant)>) -> u64 {
    match floor {
        Some((floor, at)) if at.elapsed() < FLOOR_TRUST => shown.min(floor),
        _ => shown,
    }
}

pub(crate) struct Announce<'a> {
    pub agent: &'a str,
    pub account: AccountId,
    pub treasury: AccountId,
    pub token: &'a str,
    pub allowance: u64,
    pub because: &'a str,
    pub tx: &'a str,
    pub at: OffsetDateTime,
}

pub(crate) fn allowance_message(a: &Announce<'_>) -> Value {
    json!({
        "kind": ALLOWANCE_KIND,
        "agent": a.agent,
        "account": a.account.to_string(),
        "treasury": a.treasury.to_string(),
        "token": a.token,
        "allowance": a.allowance.to_string(),
        "because": a.because,
        "tx": a.tx,
        "at": a.at.format(&Rfc3339).unwrap_or_default(),
    })
}

pub(crate) fn alias_of(key: &PrivateKey) -> Option<AccountId> {
    let public = key.public_key();
    public.is_ecdsa().then(|| public.to_account_id(0, 0))
}

pub(crate) fn fund_tx(treasury: AccountId, alias: AccountId, tinybars: i64) -> TransferTransaction {
    let mut tx = TransferTransaction::new();
    tx.hbar_transfer(treasury, Hbar::from_tinybars(-tinybars))
        .hbar_transfer(alias, Hbar::from_tinybars(tinybars));
    tx
}

pub(crate) fn approve_tx(token: TokenId, treasury: AccountId, agent: AccountId, amount: u64) -> AccountAllowanceApproveTransaction {
    let mut tx = AccountAllowanceApproveTransaction::new();
    tx.approve_token_allowance(token, treasury, agent, amount);
    tx
}

pub(crate) fn pull_tx(token: TokenId, treasury: AccountId, agent: AccountId, amount: i64) -> TransferTransaction {
    let mut tx = TransferTransaction::new();
    tx.approved_token_transfer(token, treasury, -amount).token_transfer(token, agent, amount);
    tx
}

pub(crate) fn hashscan_account(network: &str, account: &str) -> String {
    let net = if network.contains("mainnet") { "mainnet" } else { "testnet" };
    format!("https://hashscan.io/{net}/account/{account}")
}

pub(crate) fn driven_names(configured: &[String], extra: &[String]) -> Vec<String> {
    let mut names: Vec<String> = configured.iter().chain(extra).filter(|n| valid_agent_name(n)).cloned().collect();
    names.sort();
    names.dedup();
    names
}

#[derive(Debug, Default)]
struct View {
    regime: Option<Regime>,
    held_since: Option<u64>,
    pulled: u64,
    mirrored: u64,
    scanned_to: Option<String>,
    balance: Option<u64>,
    remaining: Option<u64>,
    floor: Option<(u64, Instant)>,
    funded: Option<String>,
    hint: Option<(bool, Instant)>,
    stage: &'static str,
    error: Option<String>,
    warning: Option<String>,
}

struct Agent {
    name: String,
    wallet: GeneratedWallet,
    lock: tokio::sync::Mutex<()>,
    pay: Arc<tokio::sync::Mutex<()>>,
    view: Mutex<View>,
}

impl Agent {
    fn view(&self) -> MutexGuard<'_, View> {
        self.view.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn stage(&self, stage: &'static str, error: Option<String>) {
        let mut view = self.view();
        view.stage = stage;
        view.error = error;
    }

    fn failed(&self, error: &anyhow::Error) {
        let mut view = self.view();
        if view.stage == "ready" {
            view.stage = "error";
        }
        view.error = Some(format!("{error:#}"));
    }

    fn ready(&self) -> Option<Wallet> {
        let account = self.wallet.ready_account()?;
        let view = self.view();
        (view.regime.is_some() && view.stage == "ready").then(|| Wallet { account_id: account, private_key: self.wallet.private_key() })
    }

    fn quarantined(&self, read: bool) -> bool {
        match self.view().hint {
            Some((hinted, at)) if at.elapsed() < HINT_TRUST => hinted,
            _ => read,
        }
    }
}

pub(crate) struct Funded {
    pub event: Option<Value>,
    pub available: u64,
}

pub(crate) struct Accounts {
    on: bool,
    tinybars: i64,
    network: String,
    mirror: String,
    usdc: String,
    http: reqwest::Client,
    budgets: Option<mandate::SepoliaResolver>,
    agents: BTreeMap<String, Arc<Agent>>,
    announce: mpsc::UnboundedSender<Value>,
    announcements: Mutex<Option<mpsc::UnboundedReceiver<Value>>>,
}

impl Accounts {
    pub(crate) fn from_env(
        keys: &mandate::KeyFile,
        treasury: &GeneratedWallet,
        configured: &[String],
        quarantine_mode: &str,
    ) -> anyhow::Result<Self> {
        let env = |key: &str| get_from_env_unsafe::<String>(key).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
        let on = mode(env("PAROLE_AGENT_ACCOUNTS").as_deref())?;
        let tinybars = tinybars(env("PAROLE_AGENT_HBAR").as_deref())?;
        let extra = [
            env("AUTOPILOT_DIAGNOSE_AGENT").unwrap_or_else(|| "sub.agent.root".into()),
            env("AUTOPILOT_FIX_AGENT").unwrap_or_else(|| "agent.root".into()),
            env("TRADER_AGENT").unwrap_or_else(|| "sub.agent.root".into()),
        ];
        let mut agents = BTreeMap::new();
        for name in driven_names(configured, &extra) {
            let wallet = GeneratedWallet::new(
                keys.hedera_agent_secret(&name).as_slice(),
                treasury.network(),
                Some(treasury.mirror().to_owned()),
                Some(treasury.usdc().to_owned()),
            )?
            .with_auto_association();
            agents.insert(
                name.clone(),
                Arc::new(Agent {
                    name,
                    wallet,
                    lock: tokio::sync::Mutex::new(()),
                    pay: Arc::new(tokio::sync::Mutex::new(())),
                    view: Mutex::new(View { stage: "unfunded", ..View::default() }),
                }),
            );
        }
        let (announce, announcements) = mpsc::unbounded_channel();
        Ok(Self {
            on,
            tinybars,
            network: treasury.network().to_owned(),
            mirror: treasury.mirror().to_owned(),
            usdc: treasury.usdc().to_owned(),
            http: reqwest::Client::new(),
            budgets: if quarantine_mode == "mock" { None } else { mandate::from_env().ok() },
            agents,
            announce,
            announcements: Mutex::new(Some(announcements)),
        })
    }

    pub(crate) const fn on(&self) -> bool {
        self.on
    }

    fn agent(&self, name: &str) -> anyhow::Result<&Arc<Agent>> {
        self.agents.get(name).ok_or_else(|| {
            anyhow::anyhow!(
                "{name} has no Hedera account of its own: the runner opens accounts for {}; add it to AGENT_NAMES",
                self.agents.keys().cloned().collect::<Vec<_>>().join(", ")
            )
        })
    }

    pub(crate) fn describe(&self, treasury: Option<AccountId>) -> Value {
        let agents: Vec<Value> = if self.on {
            self.agents
                .values()
                .map(|agent| {
                    let account = agent.wallet.account().map(|a| a.to_string());
                    let view = agent.view();
                    json!({
                        "agent": agent.name,
                        "accountId": account,
                        "evmAddress": agent.wallet.evm_address(),
                        "usdcBalance": view.balance,
                        "allowance": view.remaining,
                        "status": view.stage,
                        "error": view.error.as_ref().or(view.warning.as_ref()),
                        "budget": view.regime.map(|r| r.budget),
                        "quarantineCap": view.regime.map(|r| r.cap),
                        "quarantined": view.regime.map(|r| r.quarantined),
                        "pulled": view.pulled,
                        "hashscan": account.as_deref().map(|a| hashscan_account(&self.network, a)),
                    })
                })
                .collect()
        } else {
            Vec::new()
        };
        json!({
            "mode": if self.on { "on" } else { "off" },
            "hbar_per_agent": hbar_text(self.tinybars),
            "network": self.network,
            "token": self.usdc,
            "treasury": treasury.map(|t| t.to_string()),
            "budget_source": if self.budgets.is_some() { "ens" } else { "gateway" },
            "agents": agents,
        })
    }

    pub(crate) async fn wallet(&self, runner: &Runner, name: &str) -> anyhow::Result<Wallet> {
        let agent = self.agent(name)?;
        if let Some(wallet) = agent.ready() {
            return Ok(wallet);
        }
        let opened = tokio::time::timeout(STEP_TIMEOUT, self.reconcile(runner, agent)).await;
        if let Some(wallet) = agent.ready() {
            return Ok(wallet);
        }
        let reason = match opened {
            Ok(Err(error)) => format!("{error:#}"),
            Ok(Ok(())) => agent.view().stage.to_owned(),
            Err(_) => format!("Hedera took longer than {} s", STEP_TIMEOUT.as_secs()),
        };
        anyhow::bail!("{name}'s own Hedera account is not ready ({reason}); it will not pay from the shared wallet, retry once its status on the Wallets page is ready")
    }

    pub(crate) async fn paying(&self, name: &str) -> anyhow::Result<OwnedMutexGuard<()>> {
        Ok(Arc::clone(&self.agent(name)?.pay).lock_owned().await)
    }

    pub(crate) fn paid(&self, name: &str, available: u64, price: u64) {
        if let Some(agent) = self.agents.get(name) {
            let left = available.saturating_sub(price);
            let mut view = agent.view();
            view.floor = Some((left, Instant::now()));
            view.balance = Some(left);
        }
    }

    pub(crate) async fn top_up(&self, runner: &Runner, name: &str, price: u64, asset: &str) -> anyhow::Result<Funded> {
        anyhow::ensure!(
            asset.trim() == self.usdc,
            "{name} pays from its own Hedera account, which the treasury funds only in {} under an allowance, but this quote asks for {}; set PAYMENT_ASSET=usdc on the gateway or PAROLE_AGENT_ACCOUNTS=off on the runner",
            self.usdc,
            asset.trim()
        );
        let agent = self.agent(name)?;
        let _held = agent.lock.lock().await;
        let treasury = runner.hedera.ready_account().ok_or_else(|| anyhow::anyhow!(runner.hedera.not_ready_message()))?;
        let account = agent
            .wallet
            .ready_account()
            .ok_or_else(|| anyhow::anyhow!("{name}'s own Hedera account is not ready"))?;
        let shown = mirror::token_balance(&self.http, &self.mirror, &account.to_string(), &self.usdc).await?.unwrap_or(0);
        let balance = {
            let mut view = agent.view();
            view.balance = Some(shown);
            spendable(shown, view.floor)
        };
        let need = top_up_amount(balance, price);
        if need == 0 {
            return Ok(Funded { event: None, available: balance });
        }
        match tokio::time::timeout(STEP_TIMEOUT, self.reconcile_held(runner, agent)).await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                agent.failed(&error);
                anyhow::bail!("{name} did not pull from the treasury because its allowance could not be checked first: {error:#}");
            }
            Err(_) => anyhow::bail!("{name} did not pull from the treasury: checking its allowance took longer than {} s", STEP_TIMEOUT.as_secs()),
        }
        let stage = agent.view().stage;
        anyhow::ensure!(stage == "ready", "{name} did not pull from the treasury: its own account is {stage}, not ready");
        let client = agent.wallet.client().ok_or_else(|| anyhow::anyhow!("{name} has no Hedera account yet"))?;
        let token = TokenId::from_str(&self.usdc)?;
        let refused = |error: hedera::Error| self.explain_pull(agent, account, need, &error);
        let response = pull_tx(token, treasury, account, i64::try_from(need)?).execute(&client).await.map_err(refused)?;
        response.get_receipt(&client).await.map_err(refused)?;
        let tx = response.transaction_id.to_string();
        let available = balance.saturating_add(need);
        {
            let mut view = agent.view();
            view.pulled = view.pulled.saturating_add(need);
            view.balance = Some(available);
            view.remaining = view.remaining.map(|r| r.saturating_sub(need));
        }
        tracing::info!(agent = name, %account, %treasury, need, %tx, "agent pulled USDC from the treasury allowance");
        self.await_mirror(name, account, &tx, need, price).await?;
        Ok(Funded {
            event: Some(json!({
                "step": "topped_up",
                "agent": name,
                "account": account.to_string(),
                "treasury": treasury.to_string(),
                "token": self.usdc,
                "amount": need,
                "balance_before": balance,
                "transaction": tx,
                "explorer": hashscan_tx(&self.network, &tx),
            })),
            available,
        })
    }

    async fn await_mirror(&self, name: &str, account: AccountId, tx: &str, need: u64, price: u64) -> anyhow::Result<()> {
        let started = Instant::now();
        let mut last_error = None;
        loop {
            match mirror::transaction_seen(&self.http, &self.mirror, tx).await {
                Ok(true) => match mirror::token_balance(&self.http, &self.mirror, &account.to_string(), &self.usdc).await {
                    Ok(Some(shown)) if shown >= price => return Ok(()),
                    Ok(_) => {}
                    Err(error) => last_error = Some(format!("{error:#}")),
                },
                Ok(false) => {}
                Err(error) => last_error = Some(format!("{error:#}")),
            }
            if started.elapsed() >= MIRROR_WAIT {
                let looked = last_error.map(|e| format!(" (last mirror error: {e})")).unwrap_or_default();
                anyhow::bail!(
                    "{name} pulled {need} from the treasury in {tx}, but the mirror node has not shown it after {} s{looked}; the facilitator checks the payer's balance there, so the payment was not sent. The {need} stays in {account} for the next purchase",
                    MIRROR_WAIT.as_secs()
                );
            }
            tokio::time::sleep(MIRROR_POLL).await;
        }
    }

    fn explain_pull(&self, agent: &Agent, account: AccountId, need: u64, error: &hedera::Error) -> anyhow::Error {
        let over = matches!(
            failed_with(error),
            Some(hedera::Status::AmountExceedsAllowance | hedera::Status::SpenderDoesNotHaveAllowance)
        );
        if !over {
            return anyhow::anyhow!("{} could not pull {need} from the treasury: {error}", agent.name);
        }
        let view = agent.view();
        let note = match view.regime {
            Some(r) if r.quarantined => format!(" while quarantined (cap {})", r.cap),
            _ => String::new(),
        };
        anyhow::anyhow!(
            "Hedera refused the pull: the treasury's {} allowance for {} ({account}) is below {need}{note}; see {}",
            self.usdc,
            agent.name,
            hashscan_account(&self.network, &account.to_string())
        )
    }

    async fn reconcile(&self, runner: &Runner, agent: &Agent) -> anyhow::Result<()> {
        let _held = agent.lock.lock().await;
        let outcome = self.reconcile_held(runner, agent).await;
        if let Err(error) = &outcome {
            agent.failed(error);
        }
        outcome
    }

    async fn reconcile_held(&self, runner: &Runner, agent: &Agent) -> anyhow::Result<()> {
        let Some(treasury) = runner.hedera.ready_account() else {
            agent.stage("waiting", None);
            anyhow::bail!("the treasury is not ready: {}", runner.hedera.not_ready_message());
        };
        let known = agent.view().regime.map(|r| r.quarantined);
        let read = match self.regime(runner, &agent.name, known).await {
            Ok(read) => read,
            Err(error) => {
                agent.stage("no_budget", None);
                return Err(error.context(format!("reading {}'s budget", agent.name)));
            }
        };
        let account = self.open(runner, agent, treasury).await?;
        let now = Regime { quarantined: agent.quarantined(read.quarantined), ..read };
        let (owner, spender) = (treasury.to_string(), account.to_string());
        let allowance = mirror::token_allowance(&self.http, &self.mirror, &owner, &spender, &self.usdc).await?;
        let after = agent.view().scanned_to.clone();
        let pulls = mirror::approved_pulls_after(&self.http, &self.mirror, &spender, &owner, &self.usdc, after.as_deref(), SCAN_PAGES).await?;
        let balance = mirror::token_balance(&self.http, &self.mirror, &spender, &self.usdc).await?;
        let (previous, held_since, pulled, ledger) = {
            let mut view = agent.view();
            view.mirrored = view.mirrored.saturating_add(pulls.amount);
            view.scanned_to = pulls.through;
            view.pulled = view.pulled.max(view.mirrored);
            view.balance = balance;
            (view.regime, view.held_since, view.pulled, view.remaining.or(allowance.map(|a| a.amount)))
        };
        let mut plan = plan(previous, now, pulled, held_since, ledger);
        let warning = (!pulls.complete).then(|| {
            format!("still counting {}'s earlier pulls on the mirror node; its allowance can shrink but is not raised until the count is done", agent.name)
        });
        let deferred = warning.is_some() && plan.target > ledger.unwrap_or(0);
        if deferred {
            plan = Plan { target: ledger.unwrap_or(0), because: None, ..plan };
        }
        if plan.because.is_some() {
            self.approve(runner, agent, (treasury, account), now, plan).await?;
        } else {
            let mut view = agent.view();
            view.remaining = Some(ledger.unwrap_or(plan.target));
            if !deferred || view.regime.is_none() {
                view.regime = Some(now);
                view.held_since = plan.held_since;
            }
        }
        let mut view = agent.view();
        view.stage = "ready";
        view.error = None;
        view.warning = warning;
        Ok(())
    }

    async fn open(&self, runner: &Runner, agent: &Agent, treasury: AccountId) -> anyhow::Result<AccountId> {
        let mut status = self.refresh(agent).await?;
        if status == Status::Unfunded && agent.view().funded.is_none() {
            tokio::time::sleep(RECHECK_BEFORE_FUNDING).await;
            status = self.refresh(agent).await?;
            if status == Status::Unfunded {
                self.fund(runner, agent, treasury).await?;
            }
        }
        if status == Status::Unfunded {
            agent.stage("opening", None);
            for _ in 0..OPEN_POLLS {
                tokio::time::sleep(OPEN_POLL_GAP).await;
                status = self.refresh(agent).await?;
                if status != Status::Unfunded {
                    break;
                }
            }
        }
        match status {
            Status::Ready => agent.wallet.ready_account().ok_or_else(|| anyhow::anyhow!("{} lost its account", agent.name)),
            Status::Unfunded => anyhow::bail!(
                "{}'s account is being opened: the treasury sent {} HBAR to {} in {} and the mirror node has not shown it yet; it will not be sent again",
                agent.name,
                hbar_text(self.tinybars),
                agent.wallet.evm_address(),
                agent.view().funded.clone().unwrap_or_default()
            ),
            Status::Activating => anyhow::bail!("{}'s account exists but is not associated with {} yet", agent.name, self.usdc),
        }
    }

    async fn refresh(&self, agent: &Agent) -> anyhow::Result<Status> {
        match agent.wallet.refresh().await {
            Ok(status) => Ok(status),
            Err(error) => {
                agent.stage("activating", None);
                Err(error)
            }
        }
    }

    async fn fund(&self, runner: &Runner, agent: &Agent, treasury: AccountId) -> anyhow::Result<()> {
        let client = runner.hedera.client().ok_or_else(|| anyhow::anyhow!("the treasury has no account yet"))?;
        let alias = alias_of(&agent.wallet.private_key()).ok_or_else(|| anyhow::anyhow!("{}'s key has no ECDSA alias", agent.name))?;
        let response = fund_tx(treasury, alias, self.tinybars).execute(&client).await?;
        let tx = response.transaction_id.to_string();
        agent.view().funded = Some(tx.clone());
        if let Err(error) = response.get_receipt(&client).await {
            if failed_with(&error).is_some() {
                agent.view().funded = None;
            }
            return Err(anyhow::Error::new(error).context(format!("opening {}'s account in {tx}", agent.name)));
        }
        tracing::info!(agent = %agent.name, evm = agent.wallet.evm_address(), %tx, hbar = %hbar_text(self.tinybars), "treasury opened an agent account");
        Ok(())
    }

    async fn approve(&self, runner: &Runner, agent: &Agent, (treasury, account): (AccountId, AccountId), now: Regime, plan: Plan) -> anyhow::Result<()> {
        let why = plan.because.unwrap_or("budget changed");
        let client = runner.hedera.client().ok_or_else(|| anyhow::anyhow!("the treasury has no account yet"))?;
        let token = TokenId::from_str(&self.usdc)?;
        let approved = async {
            let response = approve_tx(token, treasury, account, plan.target).execute(&client).await?;
            response.get_receipt(&client).await?;
            Ok::<_, hedera::Error>(response.transaction_id.to_string())
        }
        .await;
        let tx = match approved {
            Ok(tx) => tx,
            Err(error) => {
                agent.view().remaining = None;
                return Err(anyhow::Error::new(error).context(format!("setting {}'s allowance to {}", agent.name, plan.target)));
            }
        };
        let funded = {
            let mut view = agent.view();
            view.remaining = Some(plan.target);
            view.regime = Some(now);
            view.held_since = plan.held_since;
            view.funded.clone()
        };
        tracing::info!(agent = %agent.name, %account, target = plan.target, because = why, %tx, "agent allowance set");
        let mut message = allowance_message(&Announce {
            agent: &agent.name,
            account,
            treasury,
            token: &self.usdc,
            allowance: plan.target,
            because: why,
            tx: &tx,
            at: OffsetDateTime::now_utc(),
        });
        if let (Some(funded), "opened", Some(fields)) = (funded, why, message.as_object_mut()) {
            fields.insert("account_tx".into(), Value::String(funded));
        }
        if self.announce.send(message).is_err() {
            tracing::warn!(agent = %agent.name, %tx, "allowance change not announced on HCS: the announcer has stopped");
        }
        Ok(())
    }

    async fn regime(&self, runner: &Runner, name: &str, known: Option<bool>) -> anyhow::Result<Regime> {
        if let Some(ens) = &self.budgets {
            let node = ens.resolve(name).await?;
            return Ok(Regime { budget: node.budget, cap: node.quarantine_max_per_call, quarantined: node.quarantined.is_some() });
        }
        let quarantined = if runner.watcher.enabled() {
            match runner.watcher.get(name, &runner.providers).await {
                Ok(raw) => mandate::quarantine_reason(&raw).is_some(),
                Err(error) => known.ok_or_else(|| error.context(format!("reading {name}'s quarantine")))?,
            }
        } else {
            false
        };
        for base in &runner.providers {
            let answer = self
                .http
                .post(format!("{base}/v1/authorize"))
                .timeout(Duration::from_secs(10))
                .json(&json!({ "agent": name, "amount": 0 }))
                .send()
                .await;
            let Ok(body) = answer.and_then(reqwest::Response::error_for_status) else {
                continue;
            };
            let Ok(body) = body.json::<Value>().await else {
                continue;
            };
            if let Some(budget) = budget_in_path(&body, name) {
                return Ok(Regime { budget, cap: 0, quarantined });
            }
        }
        anyhow::bail!("no ENS resolver (ETH_RPC_URL, MANDATE_REGISTRY_ADDRESS) and no provider reported {name}'s budget")
    }
}

pub(crate) fn budget_in_path(body: &Value, name: &str) -> Option<u64> {
    body.get("path")?
        .as_array()?
        .iter()
        .find(|hop| hop.get("name").and_then(Value::as_str) == Some(name))?
        .get("budget")?
        .as_u64()
}

pub(crate) async fn wallet_for(runner: &Runner, name: &str) -> anyhow::Result<Wallet> {
    if runner.accounts.on() { runner.accounts.wallet(runner, name).await } else { runner.wallet() }
}

pub(crate) fn after_quarantine(runner: &Arc<Runner>, name: &str, quarantined: bool) {
    if !runner.accounts.on() {
        return;
    }
    let Some(agent) = runner.accounts.agents.get(name).map(Arc::clone) else {
        return;
    };
    agent.view().hint = Some((quarantined, Instant::now()));
    let runner = Arc::clone(runner);
    tokio::spawn(async move {
        match tokio::time::timeout(STEP_TIMEOUT, runner.accounts.reconcile(&runner, &agent)).await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => tracing::warn!(agent = %agent.name, error = %format!("{error:#}"), "agent allowance not updated after the quarantine change"),
            Err(_) => tracing::warn!(agent = %agent.name, "agent allowance update took too long"),
        }
    });
}

pub(crate) fn spawn(runner: Arc<Runner>) {
    if !runner.accounts.on() {
        tracing::info!("agent accounts off: every agent pays from the shared Hedera wallet");
        return;
    }
    tracing::info!(
        agents = %runner.accounts.agents.keys().cloned().collect::<Vec<_>>().join(","),
        hbar = %hbar_text(runner.accounts.tinybars),
        "agent accounts on: each agent pays from its own Hedera account under a treasury allowance"
    );
    if runner.topic_id.is_none() {
        tracing::warn!("HCS_TOPIC_ID is not set: allowance changes are made on Hedera but not announced on an audit topic");
    }
    let announcements = runner.accounts.announcements.lock().unwrap_or_else(PoisonError::into_inner).take();
    if let Some(mut announcements) = announcements {
        let runner = Arc::clone(&runner);
        tokio::spawn(async move {
            while let Some(message) = announcements.recv().await {
                taint::submit(&runner, message).await;
            }
        });
    }
    tokio::spawn(async move {
        loop {
            let mut all_ready = true;
            for agent in runner.accounts.agents.values() {
                let outcome = tokio::time::timeout(STEP_TIMEOUT, runner.accounts.reconcile(&runner, agent)).await;
                match outcome {
                    Ok(Ok(())) => {}
                    Ok(Err(error)) => {
                        all_ready = false;
                        tracing::debug!(agent = %agent.name, error = %format!("{error:#}"), "agent account not ready");
                    }
                    Err(_) => all_ready = false,
                }
            }
            tokio::time::sleep(if all_ready { SWEEP_READY } else { SWEEP_WAITING }).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use hedera::TransactionId;
    use hedera_proto::services;
    use prost::Message as _;

    const NODE: AccountId = AccountId::new(0, 0, 3);

    fn body_of(bytes: &[u8]) -> services::TransactionBody {
        let list = hedera_proto::sdk::TransactionList::decode(bytes).unwrap();
        let first = list.transaction_list.first().unwrap();
        let signed = services::SignedTransaction::decode(first.signed_transaction_bytes.as_slice()).unwrap();
        services::TransactionBody::decode(signed.body_bytes.as_slice()).unwrap()
    }

    fn regime(budget: u64, cap: u64, quarantined: bool) -> Regime {
        Regime { budget, cap, quarantined }
    }

    #[test]
    fn every_agent_gets_its_own_hedera_account_key() {
        let keys = mandate::KeyFile::from_seed(mandate::keys::Seed::repeat_byte(3));
        let wallet = |secret: mandate::keys::Seed| GeneratedWallet::new(secret.as_slice(), "testnet", None, None).unwrap();
        let treasury = wallet(keys.secret(mandate::keys::HEDERA));
        let agent = wallet(keys.hedera_agent_secret("agent.root"));
        let sub = wallet(keys.hedera_agent_secret("sub.agent.root"));
        assert_ne!(agent.evm_address(), treasury.evm_address());
        assert_ne!(agent.evm_address(), sub.evm_address());
        assert_eq!(agent.evm_address(), wallet(keys.hedera_agent_secret("agent.root")).evm_address());
        let alias = alias_of(&agent.private_key()).unwrap();
        assert_eq!(alias.num, 0);
        let evm = alias.alias.unwrap().to_evm_address().unwrap().to_string().to_lowercase();
        assert_eq!(evm.trim_start_matches("0x"), agent.evm_address().to_lowercase().trim_start_matches("0x"));
    }

    #[test]
    fn the_mode_is_on_unless_turned_off() {
        assert!(mode(None).unwrap());
        assert!(mode(Some(" on ")).unwrap());
        assert!(!mode(Some("OFF")).unwrap());
        assert!(mode(Some("maybe")).is_err());
    }

    #[test]
    fn hbar_amounts_parse_to_tinybars() {
        assert_eq!(tinybars(None).unwrap(), 200_000_000);
        assert_eq!(tinybars(Some("0.5")).unwrap(), 50_000_000);
        assert_eq!(tinybars(Some("1.00000001")).unwrap(), 100_000_001);
        assert!(tinybars(Some("0")).is_err());
        assert!(tinybars(Some("-1")).is_err());
        assert!(tinybars(Some("1.000000001")).is_err());
        assert!(tinybars(Some("two")).is_err());
        assert_eq!(hbar_text(200_000_000), "2");
        assert_eq!(hbar_text(50_000_000), "0.5");
    }

    #[test]
    fn the_allowance_is_the_budget_left_or_the_quarantine_cap() {
        let free = regime(10_000, 500, false);
        let held = regime(10_000, 500, true);
        assert_eq!(plan(None, free, 0, None, None), Plan { target: 10_000, because: Some("opened"), held_since: None });
        assert_eq!(plan(Some(free), free, 2_500, None, Some(7_500)).target, 7_500);
        assert_eq!(plan(Some(free), held, 2_500, None, Some(7_500)), Plan { target: 500, because: Some("quarantined"), held_since: Some(2_500) });
        assert_eq!(plan(Some(free), held, 9_800, None, Some(200)).target, 200);
        assert_eq!(plan(Some(free), regime(10_000, 0, true), 0, None, Some(10_000)).target, 0);
        assert_eq!(plan(Some(free), regime(1_000, 500, false), 4_000, None, Some(0)).target, 0);
    }

    #[test]
    fn an_agent_pulls_only_what_the_price_needs() {
        assert_eq!(top_up_amount(0, 1_500), 1_500);
        assert_eq!(top_up_amount(400, 1_500), 1_100);
        assert_eq!(top_up_amount(2_000, 1_500), 0);
    }

    #[test]
    fn allowance_changes_follow_the_quarantine_and_the_budget() {
        let free = regime(10_000, 500, false);
        let held = regime(10_000, 500, true);
        assert_eq!(plan(None, free, 0, None, Some(10_000)).because, None);
        assert_eq!(plan(None, free, 0, None, Some(4_000)).because, Some("budget changed"));
        assert_eq!(plan(None, held, 0, None, Some(10_000)), Plan { target: 500, because: Some("quarantined"), held_since: Some(0) });
        assert_eq!(plan(None, held, 0, None, Some(300)).because, None);
        assert_eq!(plan(Some(held), free, 500, Some(0), Some(0)), Plan { target: 9_500, because: Some("cleared"), held_since: None });
        assert_eq!(plan(Some(held), held, 500, Some(0), Some(0)).because, None);
        assert_eq!(plan(Some(free), free, 3_000, None, Some(7_000)).because, None);
        assert_eq!(
            plan(Some(free), regime(20_000, 500, false), 3_000, None, Some(7_000)),
            Plan { target: 17_000, because: Some("budget changed"), held_since: None }
        );
    }

    #[test]
    fn a_quarantine_never_refills_what_was_pulled_under_it() {
        let held = regime(10_000, 5_000, true);
        let start = plan(Some(regime(10_000, 5_000, false)), held, 1_000, None, Some(9_000));
        assert_eq!(start, Plan { target: 5_000, because: Some("quarantined"), held_since: Some(1_000) });
        let flapped = plan(Some(held), regime(10_000, 0, true), 6_000, start.held_since, Some(0));
        assert_eq!((flapped.target, flapped.because), (0, None));
        let back = plan(Some(regime(10_000, 0, true)), held, 6_000, flapped.held_since, Some(0));
        assert_eq!((back.target, back.because), (0, None));
        let mid = plan(Some(held), regime(10_000, 0, true), 3_000, Some(1_000), Some(3_000));
        assert_eq!((mid.target, mid.because), (0, Some("budget changed")));
        let restored = plan(Some(regime(10_000, 0, true)), held, 3_000, mid.held_since, Some(0));
        assert_eq!((restored.target, restored.because), (3_000, Some("budget changed")));
        let lowered = plan(Some(held), regime(10_000, 2_000, true), 2_000, Some(1_000), Some(4_000));
        assert_eq!((lowered.target, lowered.because), (1_000, Some("budget changed")));
    }

    #[test]
    fn a_restart_while_quarantined_only_shrinks() {
        let held = regime(10_000, 5_000, true);
        let seen = plan(None, held, 7_000, None, Some(2_000));
        assert_eq!((seen.target, seen.because), (2_000, None));
        assert_eq!(plan(Some(held), held, 8_000, seen.held_since, Some(1_000)).target, 1_000);
        assert_eq!(plan(None, held, 7_000, None, None), Plan { target: 0, because: None, held_since: Some(2_000) });
        assert_eq!(plan(None, regime(10_000, 500, false), 7_000, None, None).because, Some("budget changed"));
        assert_eq!(plan(None, regime(7_000, 500, false), 7_000, None, None).because, None);
    }

    #[test]
    fn a_recent_payment_lowers_the_balance_the_mirror_still_shows() {
        assert_eq!(spendable(1_500, Some((0, Instant::now()))), 0);
        assert_eq!(spendable(200, Some((900, Instant::now()))), 200);
        assert_eq!(spendable(1_500, None), 1_500);
        if let Some(old) = Instant::now().checked_sub(FLOOR_TRUST * 2) {
            assert_eq!(spendable(1_500, Some((0, old))), 1_500);
        }
    }

    #[test]
    fn the_allowance_message_names_every_party() {
        let at = OffsetDateTime::from_unix_timestamp(1_796_560_000).unwrap();
        let m = allowance_message(&Announce {
            agent: "sub.agent.root",
            account: AccountId::new(0, 0, 77),
            treasury: AccountId::new(0, 0, 55),
            token: "0.0.429274",
            allowance: 500,
            because: "quarantined",
            tx: "0.0.55@1796560000.000000001",
            at,
        });
        assert_eq!(m["kind"], ALLOWANCE_KIND);
        assert_eq!(m["agent"], "sub.agent.root");
        assert_eq!(m["account"], "0.0.77");
        assert_eq!(m["treasury"], "0.0.55");
        assert_eq!(m["token"], "0.0.429274");
        assert_eq!(m["allowance"], "500");
        assert_eq!(m["because"], "quarantined");
        assert_eq!(m["tx"], "0.0.55@1796560000.000000001");
        assert_eq!(m["at"], "2026-12-06T12:26:40Z");
        assert!(m.to_string().len() < 1024);
    }

    #[test]
    fn opening_sends_hbar_from_the_treasury_to_the_agent_alias() {
        let treasury = AccountId::new(0, 0, 55);
        let key = PrivateKey::from_bytes_ecdsa(&[5u8; 32]).unwrap();
        let alias = alias_of(&key).unwrap();
        let mut tx = fund_tx(treasury, alias, 200_000_000);
        tx.transaction_id(TransactionId::generate(treasury)).node_account_ids([NODE]);
        tx.freeze().unwrap();
        let transfers = tx.get_hbar_transfers();
        assert_eq!(transfers.get(&treasury), Some(&Hbar::from_tinybars(-200_000_000)));
        assert_eq!(transfers.get(&alias), Some(&Hbar::from_tinybars(200_000_000)));
        let body = body_of(&tx.to_bytes().unwrap());
        let Some(services::transaction_body::Data::CryptoTransfer(transfer)) = body.data else { panic!("not a transfer") };
        let credited = transfer.transfers.unwrap().account_amounts.into_iter().find(|a| a.amount > 0).unwrap();
        let Some(services::account_id::Account::Alias(bytes)) = credited.account_id.unwrap().account else { panic!("not an alias") };
        let alias_key = services::Key::decode(bytes.as_slice()).unwrap();
        let Some(services::key::Key::EcdsaSecp256k1(compressed)) = alias_key.key else { panic!("not an ECDSA key alias") };
        assert_eq!(compressed, key.public_key().to_bytes_raw());
    }

    #[test]
    fn the_treasury_approves_a_usdc_allowance_for_the_agent() {
        let (token, treasury, agent) = (TokenId::new(0, 0, 429_274), AccountId::new(0, 0, 55), AccountId::new(0, 0, 77));
        let mut tx = approve_tx(token, treasury, agent, 7_500);
        tx.transaction_id(TransactionId::generate(treasury)).node_account_ids([NODE]);
        tx.freeze().unwrap();
        let approval = &tx.token_approvals()[0];
        assert_eq!((approval.token_id, approval.owner_account_id, approval.spender_account_id, approval.amount), (token, treasury, agent, 7_500));
        let body = body_of(&tx.to_bytes().unwrap());
        assert_eq!(body.transaction_id.unwrap().account_id.unwrap().account, Some(services::account_id::Account::AccountNum(55)));
        let Some(services::transaction_body::Data::CryptoApproveAllowance(approve)) = body.data else { panic!("not an approval") };
        assert_eq!(approve.token_allowances.len(), 1);
        assert_eq!(approve.token_allowances[0].amount, 7_500);
    }

    #[test]
    fn the_agent_pulls_from_the_treasury_with_an_approved_transfer_it_pays_for() {
        let (token, treasury, agent) = (TokenId::new(0, 0, 429_274), AccountId::new(0, 0, 55), AccountId::new(0, 0, 77));
        let mut tx = pull_tx(token, treasury, agent, 1_100);
        tx.transaction_id(TransactionId::generate(agent)).node_account_ids([NODE]);
        tx.freeze().unwrap();
        let moved = &tx.get_token_transfers()[&token];
        assert_eq!((moved[&treasury], moved[&agent]), (-1_100, 1_100));
        let body = body_of(&tx.to_bytes().unwrap());
        assert_eq!(body.transaction_id.unwrap().account_id.unwrap().account, Some(services::account_id::Account::AccountNum(77)));
        let Some(services::transaction_body::Data::CryptoTransfer(transfer)) = body.data else { panic!("not a transfer") };
        let lines = &transfer.token_transfers[0].transfers;
        let num = |a: &services::AccountAmount| match a.account_id.as_ref().and_then(|id| id.account.clone()) {
            Some(services::account_id::Account::AccountNum(n)) => n,
            _ => -1,
        };
        let debit = lines.iter().find(|a| num(a) == 55).unwrap();
        let credit = lines.iter().find(|a| num(a) == 77).unwrap();
        assert!(debit.is_approval && debit.amount == -1_100);
        assert!(!credit.is_approval && credit.amount == 1_100);
    }

    #[test]
    fn sdk_transaction_ids_are_found_on_the_mirror() {
        let valid_start = OffsetDateTime::from_unix_timestamp_nanos(1_796_560_000_000_000_005).unwrap();
        let id = TransactionId { account_id: AccountId::new(0, 0, 77), valid_start, nonce: None, scheduled: false };
        assert_eq!(id.to_string(), "0.0.77@1796560000.5");
        assert_eq!(mirror::mirror_transaction_id(&id.to_string()).as_deref(), Some("0.0.77-1796560000-000000005"));
    }

    #[test]
    fn the_gateway_path_gives_the_budget_of_the_named_hop() {
        let body = json!({ "path": [{ "name": "sub.agent.root", "budget": 3000 }, { "name": "agent.root", "budget": 9000 }] });
        assert_eq!(budget_in_path(&body, "agent.root"), Some(9000));
        assert_eq!(budget_in_path(&body, "root"), None);
    }

    #[test]
    fn the_driven_names_are_valid_and_unique() {
        let configured = vec!["root".to_owned(), "agent.root".to_owned(), "Bad Name".to_owned()];
        let extra = vec!["sub.agent.root".to_owned(), "agent.root".to_owned()];
        assert_eq!(driven_names(&configured, &extra), vec!["agent.root", "root", "sub.agent.root"]);
        assert_eq!(hashscan_account("hedera:mainnet", "0.0.9"), "https://hashscan.io/mainnet/account/0.0.9");
        assert_eq!(hashscan_account("testnet", "0.0.9"), "https://hashscan.io/testnet/account/0.0.9");
    }
}
