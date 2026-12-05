use alloy::primitives::{Address, Signature};
use alloy::signers::SignerSync;
use alloy::signers::local::PrivateKeySigner;

pub const SIGNATURE_HEADER: &str = "x-leash-agent-signature";

#[must_use]
pub fn agent_message(quote_id: &str, agent: &str) -> String {
    format!("leash:{quote_id}:{agent}")
}

pub struct AgentKey {
    signer: PrivateKeySigner,
}

impl AgentKey {
    pub fn parse(hex_key: &str) -> anyhow::Result<Self> {
        Ok(Self {
            signer: hex_key.trim().trim_start_matches("0x").parse()?,
        })
    }

    #[must_use]
    pub fn address(&self) -> Address {
        self.signer.address()
    }

    pub fn sign(&self, quote_id: &str, agent: &str) -> anyhow::Result<String> {
        let signature = self.signer.sign_message_sync(agent_message(quote_id, agent).as_bytes())?;
        Ok(format!("0x{}", alloy::hex::encode(signature.as_bytes())))
    }
}

#[must_use]
pub fn recover_agent(quote_id: &str, agent: &str, signature_hex: &str) -> Option<Address> {
    let bytes = alloy::hex::decode(signature_hex.trim().trim_start_matches("0x")).ok()?;
    let signature = Signature::try_from(bytes.as_slice()).ok()?;
    signature.recover_address_from_msg(agent_message(quote_id, agent).as_bytes()).ok()
}

pub fn parse_agent_keys(raw: &str) -> anyhow::Result<Vec<(String, AgentKey)>> {
    raw.split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(|entry| {
            let (name, key) = entry
                .split_once('=')
                .ok_or_else(|| anyhow::anyhow!("AGENT_KEYS entries look like name=0xkey"))?;
            Ok((name.trim().to_owned(), AgentKey::parse(key)?))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "0x59c6995e998f97a5a0044966f0945389dc9e86dae88c7a8412f4603b6b78690d";

    #[test]
    fn a_signature_recovers_to_the_agent_key() {
        let key = AgentKey::parse(KEY).unwrap();
        let sig = key.sign("q1", "sub.agent.root").unwrap();
        assert_eq!(recover_agent("q1", "sub.agent.root", &sig), Some(key.address()));
    }

    #[test]
    fn a_signature_for_another_quote_or_name_does_not_match() {
        let key = AgentKey::parse(KEY).unwrap();
        let sig = key.sign("q1", "sub.agent.root").unwrap();
        assert_ne!(recover_agent("q2", "sub.agent.root", &sig), Some(key.address()));
        assert_ne!(recover_agent("q1", "agent.root", &sig), Some(key.address()));
        assert_eq!(recover_agent("q1", "sub.agent.root", "0xnothex"), None);
    }

    #[test]
    fn agent_keys_parse_from_a_list() {
        let keys = parse_agent_keys(&format!("sub.agent.root={KEY}, agent.root={KEY}")).unwrap();
        assert_eq!(keys.len(), 2);
        assert_eq!(keys[1].0, "agent.root");
        assert!(parse_agent_keys("nonsense").is_err());
    }
}
