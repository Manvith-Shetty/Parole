use std::fmt;

use common::utils::get_from_env_unsafe;
use serde::Serialize;
use serde_json::json;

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
    Mock { http: reqwest::Client },
    Ens(mandate::EnsQuarantiner),
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Written {
    pub name: String,
    pub reason: Option<String>,
    pub proof: String,
}

impl Watcher {
    pub(crate) fn from_env() -> anyhow::Result<Self> {
        let mode: String = get_from_env_unsafe("QUARANTINE_MODE").unwrap_or_else(|_| "off".into());
        match mode.trim() {
            "" | "off" => Ok(Self::Off),
            "mock" => Ok(Self::Mock { http: reqwest::Client::new() }),
            "ens" => {
                let rpc: String = get_from_env_unsafe("ETH_RPC_URL")
                    .or_else(|_| get_from_env_unsafe("SEPOLIA_RPC_URL"))
                    .map_err(anyhow::Error::msg)?;
                let registry: String =
                    get_from_env_unsafe("MANDATE_REGISTRY_ADDRESS").map_err(anyhow::Error::msg)?;
                let key: String = get_from_env_unsafe("WATCHER_KEY").map_err(anyhow::Error::msg)?;
                let quarantiner = mandate::EnsQuarantiner::new(rpc.parse()?, registry.parse()?, &key)?;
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
            Self::Mock { http } => {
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
