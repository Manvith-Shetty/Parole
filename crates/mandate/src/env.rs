use alloy::transports::http::reqwest::Url;
use common::utils::get_from_env_unsafe;

use crate::Address;

#[derive(Debug, Clone)]
pub struct EnsEnv {
    pub rpc_url: Url,
    pub registry: Address,
}

impl EnsEnv {
    pub fn from_env() -> Result<Self, String> {
        Ok(Self {
            rpc_url: get_from_env_unsafe("ETH_RPC_URL").or_else(|_| get_from_env_unsafe("SEPOLIA_RPC_URL"))?,
            registry: get_from_env_unsafe("MANDATE_REGISTRY_ADDRESS")?,
        })
    }
}
