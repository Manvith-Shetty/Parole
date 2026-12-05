use time::OffsetDateTime;

#[derive(Debug, Clone)]
pub struct MandateNode {
    pub budget: u64,
    pub allowed_services: Vec<String>,
    pub allowed_assets: Vec<String>,
    pub rate_per_minute: u64,
    pub max_per_call: u64,
    pub expires_at: OffsetDateTime,
    pub parent: Option<String>,
    pub quarantined: Option<String>,
    pub quarantine_allows: Vec<String>,
    pub quarantine_max_per_call: u64,
    pub signer: Option<String>,
}

#[must_use]
pub fn quarantine_reason(raw: &str) -> Option<String> {
    let raw = raw.trim();
    (!raw.is_empty() && raw != "0").then(|| raw.to_owned())
}

#[derive(Debug, thiserror::Error)]
pub enum MandateError {
    #[error("mandate node {0:?} not found")]
    NotFound(String),
    #[error("mandate ancestor {0:?} expired")]
    AncestorExpired(String),
    #[error("resolving mandate node {node:?}: {source}")]
    Backend {
        node: String,
        #[source]
        source: anyhow::Error,
    },
}

pub trait MandateResolver: Send + Sync {
    fn resolve(
        &self,
        ens_name: &str,
    ) -> impl std::future::Future<Output = Result<MandateNode, MandateError>> + Send;
}
