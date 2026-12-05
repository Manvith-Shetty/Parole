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

pub const QUARANTINE_KEY: &str = "quarantined";

pub struct EnsQuarantiner {
    provider: DynProvider,
    top_registry: Address,
    watcher: Address,
}

impl EnsQuarantiner {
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

    #[must_use]
    pub const fn watcher(&self) -> Address {
        self.watcher
    }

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

    pub async fn get(&self, ens_name: &str) -> anyhow::Result<String> {
        let resolver = self.resolver_of(ens_name).await?;
        Ok(IWatchResolver::new(resolver, self.provider.clone())
            .text(namehash(ens_name), QUARANTINE_KEY.to_owned())
            .call()
            .await?)
    }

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
