//! Where an agent's inputs came from, and the watcher that quarantines an
//! agent once something untrusted reaches it.
//!
//! Text written by anyone outside the owner's tree (free-text log lines,
//! web pages, posts, other agents' messages) is untrusted. Structured fields
//! Leash's own probe produces (container state, exit code, health status,
//! HTTP status) are trusted. When untrusted text goes into an agent's
//! prompt, that agent is quarantined, and so is any agent that acts on what
//! it produced. While quarantined, a name may only buy what its
//! `quarantineAllows` record lists, up to `quarantineMaxPerCall`; every
//! payment check enforces that, wherever it runs.

use std::fmt;

use common::utils::get_from_env_unsafe;
use serde::Serialize;
use serde_json::json;

/// One piece of untrusted text that reached an agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Taint {
    /// Kind and origin, e.g. `logs:api`.
    pub source: String,
    /// Short fingerprint of the exact text, so a quarantine can be traced
    /// back to what was read.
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

/// The record value for a set of taints, e.g. `logs:api#1f3a9c0e,logs:web#77b2…`.
pub(crate) fn reason(taints: &[Taint]) -> String {
    taints.iter().map(ToString::to_string).collect::<Vec<_>>().join(",")
}

/// FNV-1a, 32 bits, as hex: a label for the text, not a security measure.
pub(crate) fn fingerprint(text: &str) -> String {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in text.as_bytes() {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    format!("{hash:08x}")
}

/// Writes quarantines where the payment checks will see them.
pub(crate) enum Watcher {
    /// Taint is tracked and shown, but nothing is quarantined (v1 behaviour).
    Off,
    /// Each gateway's demo tree (`MANDATE_MODE=mock`): the quarantine is
    /// posted to every provider the runner shops at.
    Mock { http: reqwest::Client },
    /// The ENSv2 tree on Sepolia: one `setText` per change, signed by the
    /// watcher key, which may edit only the `quarantined` record.
    Ens(mandate::EnsQuarantiner),
}

/// What a quarantine change did, for the incident log.
#[derive(Debug, Clone, Serialize)]
pub(crate) struct Written {
    pub name: String,
    pub reason: Option<String>,
    /// `mock`, or the Sepolia transaction hash.
    pub proof: String,
}

impl Watcher {
    /// `QUARANTINE_MODE`: `off` (default), `mock`, or `ens` (needs
    /// `SEPOLIA_RPC_URL`, `MANDATE_REGISTRY_ADDRESS` and `WATCHER_KEY`).
    pub(crate) fn from_env() -> anyhow::Result<Self> {
        let mode: String = get_from_env_unsafe("QUARANTINE_MODE").unwrap_or_else(|_| "off".into());
        match mode.trim() {
            "" | "off" => Ok(Self::Off),
            "mock" => Ok(Self::Mock { http: reqwest::Client::new() }),
            "ens" => {
                let rpc: String = get_from_env_unsafe("SEPOLIA_RPC_URL").map_err(anyhow::Error::msg)?;
                let registry: String =
                    get_from_env_unsafe("MANDATE_REGISTRY_ADDRESS").map_err(anyhow::Error::msg)?;
                let key: String = get_from_env_unsafe("WATCHER_KEY").map_err(anyhow::Error::msg)?;
                let quarantiner = mandate::EnsQuarantiner::new(rpc.parse()?, registry.parse()?, &key)?;
                tracing::info!(watcher = %quarantiner.watcher(), "quarantines go to ENS on Sepolia");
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

    /// Quarantines `name` (or clears it, with `reason` `None`).
    pub(crate) async fn set(&self, name: &str, reason: Option<&str>, providers: &[String]) -> anyhow::Result<Written> {
        let proof = match self {
            Self::Off => anyhow::bail!("quarantine is off"),
            Self::Mock { http } => {
                let mut reached = 0;
                for base in providers {
                    let response = http
                        .post(format!("{base}/v1/mandate/quarantine"))
                        .json(&json!({ "name": name, "reason": reason }))
                        .timeout(std::time::Duration::from_secs(5))
                        .send()
                        .await;
                    if response.is_ok_and(|r| r.status().is_success()) {
                        reached += 1;
                    }
                }
                anyhow::ensure!(reached > 0, "no provider accepted the quarantine (are they in MANDATE_MODE=mock?)");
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
    fn a_reason_lists_every_source() {
        let taints = vec![Taint::new("logs:api", "a"), Taint::new("logs:web", "b")];
        let r = reason(&taints);
        assert!(r.starts_with("logs:api#"), "{r}");
        assert!(r.contains(",logs:web#"), "{r}");
    }
}
