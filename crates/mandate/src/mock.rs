use std::collections::HashMap;
use std::sync::Mutex;

use crate::resolver::{MandateError, MandateNode, MandateResolver};

#[derive(Default)]
pub struct MockResolver {
    nodes: Mutex<HashMap<String, MandateNode>>,
}

impl MockResolver {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&self, name: impl Into<String>, node: MandateNode) {
        self.lock().insert(name.into(), node);
    }

    pub fn revoke(&self, name: &str) -> bool {
        self.lock().get_mut(name).map(|node| node.expires_at = time::OffsetDateTime::UNIX_EPOCH).is_some()
    }

    pub fn quarantine(&self, name: &str, reason: Option<&str>) -> bool {
        self.lock()
            .get_mut(name)
            .map(|node| node.quarantined = reason.and_then(crate::resolver::quarantine_reason))
            .is_some()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, MandateNode>> {
        self.nodes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl MandateResolver for MockResolver {
    async fn resolve(&self, ens_name: &str) -> Result<MandateNode, MandateError> {
        self.lock()
            .get(ens_name)
            .cloned()
            .ok_or_else(|| MandateError::NotFound(ens_name.to_owned()))
    }
}
