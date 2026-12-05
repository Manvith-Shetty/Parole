//! Writes an agent's `quarantined` text record on its ENSv2 name.
//!
//! The watcher key holding this permission is delegated, per name, the right
//! to edit exactly one record (`quarantined`) through ENSv2 Enhanced Access
//! Control (`authorizeTextRoles`). It can freeze an agent and clear it again,
//! but it can't touch `budget`, `allowedServices` or anything else. Every
//! payment check (the gateway's [`MandateGuard`](crate::MandateGuard)) and
//! every trade (`LeashLedger` on Sepolia) reads the record fresh, so a
//! quarantine is enforced from the next block on, by whoever checks.

use alloy::primitives::{Address, B256, keccak256};
use alloy::providers::{DynProvider, Provider, ProviderBuilder};
use alloy::signers::local::PrivateKeySigner;
use alloy::sol;
use alloy::transports::http::reqwest::Url;

sol! {
    #[sol(rpc)]
    interface IWatchRegistry {
        function getSubregistry(string calldata label) external view returns (address);
        function getResolver(string calldata label) external view returns (address);
    }

    #[sol(rpc)]
    interface IWatchResolver {
        function text(bytes32 node, string calldata key) external view returns (string memory);
        function setText(bytes32 node, string calldata key, string calldata value) external;
    }
}

/// The record every check reads.
pub const QUARANTINE_KEY: &str = "quarantined";

/// Sets and clears quarantines on a live ENSv2 tree.
pub struct EnsQuarantiner {
    provider: DynProvider,
    top_registry: Address,
    watcher: Address,
}

impl EnsQuarantiner {
    /// Connects with the watcher's key (hex, with or without `0x`).
    ///
    /// # Errors
    ///
    /// When the key doesn't parse.
    pub fn new(rpc_url: Url, top_registry: Address, watcher_key: &str) -> anyhow::Result<Self> {
        let signer: PrivateKeySigner = watcher_key.trim().trim_start_matches("0x").parse()?;
        let watcher = signer.address();
        let provider = ProviderBuilder::new().wallet(signer).connect_http(rpc_url).erased();
        Ok(Self {
            provider,
            top_registry,
            watcher,
        })
    }

    /// The watcher's address, which must hold the `quarantined` text role on
    /// every name it may freeze.
    #[must_use]
    pub const fn watcher(&self) -> Address {
        self.watcher
    }

    /// Quarantines `ens_name` with `reason`, or clears it when `reason` is
    /// `None`. Waits for the transaction to be mined and returns its hash.
    ///
    /// # Errors
    ///
    /// When the name doesn't resolve or the transaction fails (for example
    /// because the watcher wasn't granted the role on this name).
    pub async fn set(&self, ens_name: &str, reason: Option<&str>) -> anyhow::Result<B256> {
        let resolver = self.resolver_of(ens_name).await?;
        let value = reason.map_or_else(|| "0".to_owned(), ToOwned::to_owned);
        let receipt = IWatchResolver::new(resolver, self.provider.clone())
            .setText(namehash(ens_name), QUARANTINE_KEY.to_owned(), value)
            .send()
            .await?
            .get_receipt()
            .await?;
        anyhow::ensure!(receipt.status(), "quarantine transaction reverted: {}", receipt.transaction_hash);
        Ok(receipt.transaction_hash)
    }

    /// The current record, as stored.
    ///
    /// # Errors
    ///
    /// When the name doesn't resolve or the read fails.
    pub async fn get(&self, ens_name: &str) -> anyhow::Result<String> {
        let resolver = self.resolver_of(ens_name).await?;
        Ok(IWatchResolver::new(resolver, self.provider.clone())
            .text(namehash(ens_name), QUARANTINE_KEY.to_owned())
            .call()
            .await?)
    }

    /// Walks down from the top registry to the resolver holding `ens_name`.
    async fn resolver_of(&self, ens_name: &str) -> anyhow::Result<Address> {
        let labels: Vec<&str> = ens_name.split('.').collect();
        anyhow::ensure!(labels.iter().all(|l| !l.is_empty()), "bad name {ens_name:?}");
        let mut registry = self.top_registry;
        for depth in (1..labels.len()).rev() {
            let next = IWatchRegistry::new(registry, self.provider.clone())
                .getSubregistry(labels[depth].to_owned())
                .call()
                .await?;
            anyhow::ensure!(!next.is_zero(), "{} has no subregistry (expired or revoked?)", labels[depth..].join("."));
            registry = next;
        }
        let resolver = IWatchRegistry::new(registry, self.provider.clone())
            .getResolver(labels[0].to_owned())
            .call()
            .await?;
        anyhow::ensure!(!resolver.is_zero(), "{ens_name} has no resolver (expired or revoked?)");
        Ok(resolver)
    }
}

fn namehash(name: &str) -> B256 {
    name.split('.').rev().fold(B256::ZERO, |node, label| {
        keccak256([node.as_slice(), keccak256(label.as_bytes()).as_slice()].concat())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn namehash_matches_the_registrar_and_ledger() {
        // Same derivation as LeashLedger and DeployMandate: keccak(parent, keccak(label)).
        let root = keccak256([B256::ZERO.as_slice(), keccak256(b"root").as_slice()].concat());
        let agent = keccak256([root.as_slice(), keccak256(b"agent").as_slice()].concat());
        assert_eq!(namehash("agent.root"), agent);
    }

    #[test]
    fn a_watcher_key_parses_with_or_without_prefix() {
        let key = "0x59c6995e998f97a5a0044966f0945389dc9e86dae88c7a8412f4603b6b78690d";
        let url: Url = "http://localhost:8545".parse().unwrap();
        let a = EnsQuarantiner::new(url.clone(), Address::ZERO, key).unwrap();
        let b = EnsQuarantiner::new(url, Address::ZERO, key.trim_start_matches("0x")).unwrap();
        assert_eq!(a.watcher(), b.watcher());
    }
}
