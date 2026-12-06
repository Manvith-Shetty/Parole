use std::path::{Path, PathBuf};

use alloy::primitives::{Address, B256, keccak256};
use alloy::signers::local::PrivateKeySigner;
use serde::{Deserialize, Serialize};

use crate::signing::AgentKey;

pub type Seed = B256;

pub const DEFAULT_KEY_FILE: &str = ".parole/keys.json";

pub const WATCHER: &str = "watcher";
pub const TRADER: &str = "trader";
pub const HEDERA: &str = "hedera";
pub const HEDERA_AGENT: &str = "hedera-agent";

#[derive(Serialize, Deserialize)]
struct Stored {
    version: u8,
    seed: String,
}

pub struct KeyFile {
    seed: B256,
    path: PathBuf,
    created: bool,
}

impl std::fmt::Debug for KeyFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeyFile").field("path", &self.path).finish_non_exhaustive()
    }
}

impl KeyFile {
    pub fn from_env() -> anyhow::Result<Self> {
        let path = std::env::var("PAROLE_KEY_FILE")
            .ok()
            .filter(|p| !p.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_KEY_FILE.to_owned());
        Self::load_or_create(Path::new(path.trim()))
    }

    pub fn load_or_create(path: &Path) -> anyhow::Result<Self> {
        if path.exists() {
            let raw = std::fs::read_to_string(path)?;
            let stored: Stored = serde_json::from_str(&raw)
                .map_err(|e| anyhow::anyhow!("{} is not a Parole key file: {e}", path.display()))?;
            anyhow::ensure!(stored.version == 1, "{} has unknown version {}", path.display(), stored.version);
            let seed: B256 = stored.seed.trim().parse()?;
            anyhow::ensure!(seed != B256::ZERO, "{} holds an empty seed", path.display());
            return Ok(Self { seed, path: path.to_owned(), created: false });
        }
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)?;
        }
        let seed = PrivateKeySigner::random().to_bytes();
        let body = serde_json::to_string_pretty(&Stored { version: 1, seed: seed.to_string() })?;
        write_private(path, body.as_bytes())?;
        Ok(Self { seed, path: path.to_owned(), created: true })
    }

    #[must_use]
    pub fn from_seed(seed: B256) -> Self {
        Self { seed, path: PathBuf::new(), created: false }
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    #[must_use]
    pub const fn created(&self) -> bool {
        self.created
    }

    #[must_use]
    pub fn secret(&self, role: &str) -> B256 {
        let mut counter: u32 = 0;
        loop {
            let mut input = Vec::with_capacity(64 + role.len());
            input.extend_from_slice(self.seed.as_slice());
            input.extend_from_slice(b"leash:");
            input.extend_from_slice(role.as_bytes());
            input.extend_from_slice(&counter.to_be_bytes());
            let candidate = keccak256(&input);
            if PrivateKeySigner::from_bytes(&candidate).is_ok() {
                return candidate;
            }
            counter += 1;
        }
    }

    #[must_use]
    pub fn signer(&self, role: &str) -> PrivateKeySigner {
        PrivateKeySigner::from_bytes(&self.secret(role)).expect("secret() only returns valid keys")
    }

    #[must_use]
    pub fn address(&self, role: &str) -> Address {
        self.signer(role).address()
    }

    #[must_use]
    pub fn hedera_agent_secret(&self, name: &str) -> B256 {
        self.secret(&format!("{HEDERA_AGENT}:{name}"))
    }

    #[must_use]
    pub fn agent_key(&self, name: &str) -> AgentKey {
        AgentKey::from_signer(self.signer(&format!("signer:{name}")))
    }
}

pub const RAW_KEY_VARS: &[&str] = &[
    "HEDERA_PRIVATE_KEY",
    "HEDERA_OPERATOR_KEY",
    "AGENT_KEY",
    "AGENT_KEYS",
    "WATCHER_KEY",
    "TRADER_KEY",
    "DEPLOYER_KEY",
];

pub fn refuse_old_names() -> anyhow::Result<()> {
    let old: Vec<String> = std::env::vars().map(|(k, _)| k).filter(|k| k.starts_with("LEASH_")).collect();
    anyhow::ensure!(
        old.is_empty(),
        "the project is now called Parole; rename {} to {}",
        old.join(", "),
        old.iter().map(|k| k.replacen("LEASH_", "PAROLE_", 1)).collect::<Vec<_>>().join(", ")
    );
    Ok(())
}

pub fn refuse_raw_keys() -> anyhow::Result<()> {
    refuse_old_names()?;
    let found: Vec<&str> = RAW_KEY_VARS
        .iter()
        .copied()
        .filter(|name| std::env::var(name).is_ok_and(|v| !v.trim().is_empty()))
        .collect();
    anyhow::ensure!(
        found.is_empty(),
        "private keys don't belong in the environment ({}); Parole creates its own wallets in PAROLE_KEY_FILE, remove these",
        found.join(", ")
    );
    Ok(())
}

#[cfg(unix)]
fn write_private(path: &Path, body: &[u8]) -> anyhow::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?;
    file.write_all(body)?;
    Ok(())
}

#[cfg(not(unix))]
fn write_private(path: &Path, body: &[u8]) -> anyhow::Result<()> {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(body)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_get_different_stable_keys() {
        let keys = KeyFile::from_seed(B256::repeat_byte(7));
        assert_eq!(keys.address(WATCHER), KeyFile::from_seed(B256::repeat_byte(7)).address(WATCHER));
        assert_ne!(keys.address(WATCHER), keys.address(TRADER));
        assert_ne!(keys.agent_key("sub.agent.root").address(), keys.agent_key("agent.root").address());
        assert_ne!(keys.address(WATCHER), KeyFile::from_seed(B256::repeat_byte(8)).address(WATCHER));
    }

    #[test]
    fn every_agent_gets_its_own_hedera_secret() {
        let keys = KeyFile::from_seed(B256::repeat_byte(7));
        let agent = keys.hedera_agent_secret("agent.root");
        assert_eq!(agent, KeyFile::from_seed(B256::repeat_byte(7)).hedera_agent_secret("agent.root"));
        assert_ne!(agent, keys.hedera_agent_secret("sub.agent.root"));
        assert_ne!(agent, keys.secret(HEDERA));
        assert_ne!(agent, keys.secret("signer:agent.root"));
        assert_ne!(agent, KeyFile::from_seed(B256::repeat_byte(8)).hedera_agent_secret("agent.root"));
    }

    #[test]
    fn the_file_is_created_once_and_read_back() {
        let dir = std::env::temp_dir().join(format!("parole-keys-{}", std::process::id()));
        let path = dir.join("keys.json");
        let _ = std::fs::remove_dir_all(&dir);
        let first = KeyFile::load_or_create(&path).unwrap();
        assert!(first.created());
        let second = KeyFile::load_or_create(&path).unwrap();
        assert!(!second.created());
        assert_eq!(first.address(TRADER), second.address(TRADER));
        assert!(!format!("{second:?}").contains(&second.seed.to_string()));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
