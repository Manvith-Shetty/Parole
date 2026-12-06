use std::collections::HashMap;
use std::fmt;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use common::utils::get_from_env_unsafe;
use serde::Serialize;
use serde_json::{Value, json};

use super::parole::{self, ReleaseFields};
use super::{Runner, discover};

pub(crate) const QUARANTINE_KIND: &str = "parole.quarantine.v1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Taint {
    pub source: String,
    pub fingerprint: String,
}

impl Taint {
    pub(crate) fn new(source: impl Into<String>, text: &str) -> Self {
        Self {
            source: source.into(),
            fingerprint: fingerprint(text),
        }
    }
}

impl fmt::Display for Taint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}#{}", self.source, self.fingerprint)
    }
}

pub(crate) fn reason(taints: &[Taint]) -> String {
    taints.iter().map(ToString::to_string).collect::<Vec<_>>().join(",")
}

pub(crate) fn fingerprint(text: &str) -> String {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in text.as_bytes() {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    format!("{hash:08x}")
}

pub(crate) enum Watcher {
    Off,
    Mock { http: reqwest::Client, last: std::sync::Mutex<HashMap<String, String>> },
    Ens(mandate::EnsQuarantiner),
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Written {
    pub name: String,
    pub reason: Option<String>,
    pub proof: String,
}

impl Watcher {
    pub(crate) fn from_env(keys: &mandate::KeyFile) -> anyhow::Result<Self> {
        let mode: String = get_from_env_unsafe("QUARANTINE_MODE").unwrap_or_else(|_| "off".into());
        match mode.trim() {
            "" | "off" => Ok(Self::Off),
            "mock" => Ok(Self::Mock { http: reqwest::Client::new(), last: std::sync::Mutex::new(HashMap::new()) }),
            "ens" => {
                let rpc: String = get_from_env_unsafe("ETH_RPC_URL")
                    .or_else(|_| get_from_env_unsafe("SEPOLIA_RPC_URL"))
                    .map_err(anyhow::Error::msg)?;
                let registry: String =
                    get_from_env_unsafe("MANDATE_REGISTRY_ADDRESS").map_err(anyhow::Error::msg)?;
                let quarantiner = mandate::EnsQuarantiner::with_signer(
                    rpc.parse()?,
                    registry.parse()?,
                    keys.signer(mandate::keys::WATCHER),
                );
                tracing::info!(watcher = %quarantiner.watcher(), "quarantines go to ENS");
                Ok(Self::Ens(quarantiner))
            }
            other => anyhow::bail!("QUARANTINE_MODE {other:?}: use off, mock or ens"),
        }
    }

    pub(crate) const fn enabled(&self) -> bool {
        !matches!(self, Self::Off)
    }

    pub(crate) const fn mode(&self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Mock { .. } => "mock",
            Self::Ens(_) => "ens",
        }
    }

    pub(crate) async fn set(&self, name: &str, reason: Option<&str>, providers: &[String]) -> anyhow::Result<Written> {
        let proof = match self {
            Self::Off => anyhow::bail!("quarantine is off"),
            Self::Mock { http, last } => {
                let mut reached = 0;
                for base in providers {
                    let response = http
                        .post(format!("{base}/v1/mandate/quarantine"))
                        .bearer_auth(super::gateway_admin_token())
                        .json(&json!({ "name": name, "reason": reason }))
                        .timeout(std::time::Duration::from_secs(5))
                        .send()
                        .await;
                    if response.is_ok_and(|r| r.status().is_success()) {
                        reached += 1;
                    }
                }
                anyhow::ensure!(
                    !providers.is_empty() && reached == providers.len(),
                    "only {reached} of {} providers accepted the quarantine (are they all in MANDATE_MODE=mock, with the name seeded?)",
                    providers.len()
                );
                last.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .insert(name.to_owned(), reason.unwrap_or("0").to_owned());
                format!("mock ({reached} provider{})", if reached == 1 { "" } else { "s" })
            }
            Self::Ens(q) => q.set(name, reason).await?.to_string(),
        };
        Ok(Written {
            name: name.to_owned(),
            reason: reason.map(ToOwned::to_owned),
            proof,
        })
    }

    pub(crate) async fn get(&self, name: &str, providers: &[String]) -> anyhow::Result<String> {
        match self {
            Self::Off => anyhow::bail!("quarantine is off"),
            Self::Mock { http, last } => {
                let known = last.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(name).cloned();
                if let Some(value) = known {
                    return Ok(value);
                }
                for base in providers {
                    let response = http
                        .get(format!("{base}/v1/mandate/quarantine?name={name}"))
                        .bearer_auth(super::gateway_admin_token())
                        .timeout(std::time::Duration::from_secs(5))
                        .send()
                        .await;
                    let Ok(response) = response.and_then(reqwest::Response::error_for_status) else {
                        continue;
                    };
                    if let Ok(body) = response.json::<Value>().await {
                        return Ok(body.get("quarantined").and_then(Value::as_str).unwrap_or_default().to_owned());
                    }
                }
                anyhow::bail!("no provider reported {name}'s quarantine")
            }
            Self::Ens(q) => q.get(name).await,
        }
    }
}

pub(crate) async fn write(runner: &Arc<Runner>, name: &str, reason: Option<&str>, because: &str) -> anyhow::Result<Written> {
    write_held(runner, name, reason, because, true).await
}

pub(crate) async fn write_in_incident(runner: &Arc<Runner>, name: &str, reason: Option<&str>, because: &str) -> anyhow::Result<Written> {
    write_held(runner, name, reason, because, false).await
}

async fn write_held(runner: &Arc<Runner>, name: &str, reason: Option<&str>, because: &str, hold: bool) -> anyhow::Result<Written> {
    let gate = runner.paroles.gate(name);
    let guard = gate.lock().await;
    let written = set(runner, name, reason).await?;
    let change = runner.paroles.wrote(name, reason.is_some(), hold);
    parole::after_write(runner, &written, because, change, None);
    drop(guard);
    Ok(written)
}

pub(crate) async fn set(runner: &Runner, name: &str, reason: Option<&str>) -> anyhow::Result<Written> {
    let providers: Vec<String> = if runner.watcher.mode() == "mock" {
        discover(runner).await.into_iter().map(|d| d.base_url).collect()
    } else {
        Vec::new()
    };
    let mut result = runner.watcher.set(name, reason, &providers).await;
    for wait in [1, 3] {
        if result.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_secs(wait)).await;
        result = runner.watcher.set(name, reason, &providers).await;
    }
    result
}

pub(crate) fn audit_message(written: &Written, because: &str, mode: &str, release: &ReleaseFields) -> Value {
    let mut message = json!({
        "kind": QUARANTINE_KIND,
        "agent": written.name,
        "quarantined": written.reason.is_some(),
        "reason": written.reason,
        "because": because,
        "mode": mode,
        "proof": written.proof,
        "at": time::OffsetDateTime::now_utc()
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap_or_default(),
    });
    release.merge_into(&mut message);
    message
}

pub(crate) async fn submit(runner: &Runner, message: Value) {
    let Some(topic) = runner.topic_id.as_deref().and_then(|t| hedera::TopicId::from_str(t).ok()) else {
        return;
    };
    let kind = message.get("kind").and_then(Value::as_str).unwrap_or("message").to_owned();
    let Some(client) = runner.hedera.ready_account().and_then(|_| runner.hedera.client()) else {
        tracing::warn!(%kind, "{kind} not recorded on HCS: {}", runner.hedera.not_ready_message());
        return;
    };
    let body = message.to_string();
    let mut delay = Duration::from_millis(500);
    for attempt in 1..=3 {
        let sent = hedera::TopicMessageSubmitTransaction::new()
            .topic_id(topic)
            .message(body.clone())
            .execute(&client)
            .await;
        let outcome = match sent {
            Ok(response) => response.get_receipt(&client).await.map(|_| ()).map_err(|e| e.to_string()),
            Err(error) => Err(error.to_string()),
        };
        match outcome {
            Ok(()) => return,
            Err(error) if attempt == 3 => tracing::warn!(%error, %kind, "{kind} not recorded on HCS"),
            Err(_) => {
                tokio::time::sleep(delay).await;
                delay *= 2;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_text_gets_the_same_fingerprint() {
        assert_eq!(fingerprint("WARN no route"), fingerprint("WARN no route"));
        assert_ne!(fingerprint("WARN no route"), fingerprint("WARN no route!"));
        assert_eq!(fingerprint("").len(), 8);
    }

    #[test]
    fn the_audit_message_says_who_and_why() {
        let written = Written { name: "sub.agent.root".into(), reason: Some("logs:api#1234abcd".into()), proof: "0xabc".into() };
        let m = audit_message(&written, "read untrusted logs", "ens", &ReleaseFields::default());
        assert_eq!(m["kind"], QUARANTINE_KIND);
        assert_eq!(m["agent"], "sub.agent.root");
        assert_eq!(m["quarantined"], true);
        assert_eq!(m["reason"], "logs:api#1234abcd");
        let cleared = Written { name: "sub.agent.root".into(), reason: None, proof: "0xdef".into() };
        assert_eq!(audit_message(&cleared, "clean decision", "ens", &ReleaseFields::default())["quarantined"], false);
    }

    #[test]
    fn a_reason_lists_every_source() {
        let taints = vec![Taint::new("logs:api", "a"), Taint::new("logs:web", "b")];
        let r = reason(&taints);
        assert!(r.starts_with("logs:api#"), "{r}");
        assert!(r.contains(",logs:web#"), "{r}");
    }
}
