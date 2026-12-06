use std::str::FromStr;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use hedera::{AccountId, Client, PrivateKey, TokenAssociateTransaction, TokenId};
use serde_json::{Value, json};

use crate::mirror;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Unfunded,
    Activating,
    Ready,
}

impl Status {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Unfunded => "unfunded",
            Self::Activating => "activating",
            Self::Ready => "ready",
        }
    }
}

struct Inner {
    account: Option<AccountId>,
    status: Status,
    error: Option<String>,
}

pub struct GeneratedWallet {
    key: PrivateKey,
    evm: String,
    network: String,
    mirror: String,
    usdc: String,
    http: reqwest::Client,
    auto_association: bool,
    inner: RwLock<Inner>,
}

impl std::fmt::Debug for GeneratedWallet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GeneratedWallet").field("evm", &self.evm).finish_non_exhaustive()
    }
}

impl GeneratedWallet {
    pub fn new(secret: &[u8], network: &str, mirror: Option<String>, usdc: Option<String>) -> anyhow::Result<Self> {
        let key = PrivateKey::from_bytes_ecdsa(secret).map_err(|e| anyhow::anyhow!("bad generated Hedera key: {e}"))?;
        let evm = key
            .public_key()
            .to_evm_address()
            .ok_or_else(|| anyhow::anyhow!("generated Hedera key has no EVM address"))?
            .to_string();
        let evm = if evm.starts_with("0x") { evm } else { format!("0x{evm}") };
        Ok(Self {
            key,
            evm,
            network: network.to_owned(),
            mirror: mirror
                .filter(|m| !m.trim().is_empty())
                .unwrap_or_else(|| mirror::default_mirror(network).to_owned())
                .trim_end_matches('/')
                .to_owned(),
            usdc: usdc
                .filter(|u| !u.trim().is_empty())
                .unwrap_or_else(|| mirror::default_usdc(network).to_owned()),
            http: reqwest::Client::new(),
            auto_association: false,
            inner: RwLock::new(Inner { account: None, status: Status::Unfunded, error: None }),
        })
    }

    #[must_use]
    pub const fn with_auto_association(mut self) -> Self {
        self.auto_association = true;
        self
    }

    #[must_use]
    pub fn usdc(&self) -> &str {
        &self.usdc
    }

    #[must_use]
    pub fn mirror(&self) -> &str {
        &self.mirror
    }

    #[must_use]
    pub fn network(&self) -> &str {
        &self.network
    }

    #[must_use]
    pub fn evm_address(&self) -> &str {
        &self.evm
    }

    #[must_use]
    pub fn private_key(&self) -> PrivateKey {
        self.key.clone()
    }

    #[must_use]
    pub fn public_key(&self) -> String {
        self.key.public_key().to_string_der()
    }

    #[must_use]
    pub fn account(&self) -> Option<AccountId> {
        self.read().account
    }

    #[must_use]
    pub fn ready_account(&self) -> Option<AccountId> {
        let inner = self.read();
        (inner.status == Status::Ready).then_some(inner.account).flatten()
    }

    #[must_use]
    pub fn status(&self) -> Status {
        self.read().status
    }

    #[must_use]
    pub fn client(&self) -> Option<Client> {
        let account = self.account()?;
        let client = if self.network.contains("mainnet") { Client::for_mainnet() } else { Client::for_testnet() };
        client.set_operator(account, self.key.clone());
        Some(client)
    }

    #[must_use]
    pub fn not_ready_message(&self) -> String {
        match self.status() {
            Status::Ready => String::new(),
            Status::Unfunded => format!(
                "the agents' Hedera wallet is not funded yet: send a few HBAR to {} on Hedera {}, then USDC",
                self.evm, self.network
            ),
            Status::Activating => "the agents' Hedera wallet is being activated, try again in a few seconds".to_owned(),
        }
    }

    #[must_use]
    pub fn describe(&self) -> Value {
        let inner = self.read();
        json!({
            "evm_address": self.evm,
            "public_key": self.public_key(),
            "account_id": inner.account.map(|a| a.to_string()),
            "status": inner.status.as_str(),
            "error": inner.error,
            "network": self.network,
            "usdc": self.usdc,
        })
    }

    pub async fn refresh(&self) -> anyhow::Result<Status> {
        let found = mirror::account_by_evm(&self.http, &self.mirror, &self.evm).await?;
        let Some(found) = found else {
            self.set(None, Status::Unfunded, None);
            return Ok(Status::Unfunded);
        };
        let account = AccountId::from_str(&found.account)?;
        let associated = if self.auto_association {
            let held = mirror::token_relationships(&self.http, &self.mirror, &found.account).await?;
            mirror::can_receive(&held, &self.usdc, found.max_auto_associations)
        } else {
            mirror::holds_token(&self.http, &self.mirror, &found.account, &self.usdc).await?
        };
        if found.has_key && associated {
            self.set(Some(account), Status::Ready, None);
            return Ok(Status::Ready);
        }
        self.set(Some(account), Status::Activating, None);
        let client = self.client().ok_or_else(|| anyhow::anyhow!("no account yet"))?;
        let outcome = async {
            associate_tx(account, TokenId::from_str(&self.usdc)?)
                .execute(&client)
                .await?
                .get_receipt(&client)
                .await?;
            anyhow::Ok(())
        }
        .await;
        if let Err(error) = outcome {
            let text = error.to_string();
            if !error.downcast_ref::<hedera::Error>().is_some_and(already_associated) {
                self.set(Some(account), Status::Activating, Some(text.clone()));
                anyhow::bail!("activating the Hedera wallet failed: {text}");
            }
        }
        self.set(Some(account), Status::Ready, None);
        Ok(Status::Ready)
    }

    pub fn spawn_watch(self: &Arc<Self>, label: &'static str) {
        let wallet = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                let wait = match wallet.refresh().await {
                    Ok(Status::Ready) => Duration::from_secs(300),
                    Ok(_) => Duration::from_secs(15),
                    Err(error) => {
                        tracing::warn!(%error, wallet = label, "Hedera wallet check failed");
                        Duration::from_secs(30)
                    }
                };
                tokio::time::sleep(wait).await;
            }
        });
    }

    fn set(&self, account: Option<AccountId>, status: Status, error: Option<String>) {
        let mut inner = self.inner.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        let changed = inner.status != status;
        inner.account = account;
        inner.status = status;
        inner.error = error;
        drop(inner);
        if changed {
            tracing::info!(evm = %self.evm, status = status.as_str(), "Hedera wallet");
        }
    }

    fn read(&self) -> std::sync::RwLockReadGuard<'_, Inner> {
        self.inner.read().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[must_use]
pub fn associate_tx(account: AccountId, token: TokenId) -> TokenAssociateTransaction {
    let mut tx = TokenAssociateTransaction::new();
    tx.account_id(account).token_ids([token]);
    tx
}

#[must_use]
pub const fn failed_with(error: &hedera::Error) -> Option<hedera::Status> {
    match error {
        hedera::Error::ReceiptStatus { status, .. } | hedera::Error::TransactionPreCheckStatus { status, .. } => Some(*status),
        _ => None,
    }
}

#[must_use]
pub fn already_associated(error: &hedera::Error) -> bool {
    failed_with(error) == Some(hedera::Status::TokenAlreadyAssociatedToAccount)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_existing_association_is_not_an_error() {
        let already = hedera::Error::ReceiptStatus { status: hedera::Status::TokenAlreadyAssociatedToAccount, transaction_id: None };
        assert!(already_associated(&already));
        let other = hedera::Error::ReceiptStatus { status: hedera::Status::InsufficientPayerBalance, transaction_id: None };
        assert!(!already_associated(&other));
        assert_eq!(failed_with(&other), Some(hedera::Status::InsufficientPayerBalance));
    }

    #[test]
    fn the_association_names_the_account_and_the_token() {
        let account = AccountId::new(0, 0, 4242);
        let token = TokenId::new(0, 0, 429_274);
        let mut tx = associate_tx(account, token);
        tx.transaction_id(hedera::TransactionId::generate(account)).node_account_ids([AccountId::new(0, 0, 3)]);
        tx.freeze().unwrap();
        assert_eq!(tx.get_account_id(), Some(account));
        assert_eq!(tx.get_token_ids(), &[token]);
        assert!(!tx.to_bytes().unwrap().is_empty());
    }

    #[test]
    fn auto_association_is_opt_in() {
        let wallet = GeneratedWallet::new(&[7u8; 32], "testnet", None, None).unwrap();
        assert!(!wallet.auto_association);
        assert!(wallet.with_auto_association().auto_association);
    }

    #[test]
    fn a_generated_wallet_starts_unfunded_with_an_evm_address() {
        let secret = [7u8; 32];
        let wallet = GeneratedWallet::new(&secret, "testnet", None, None).unwrap();
        assert!(wallet.evm_address().starts_with("0x"));
        assert_eq!(wallet.evm_address().len(), 42);
        assert_eq!(wallet.status(), Status::Unfunded);
        assert!(wallet.not_ready_message().contains(wallet.evm_address()));
        assert!(!format!("{wallet:?}").contains("private"));
    }
}
