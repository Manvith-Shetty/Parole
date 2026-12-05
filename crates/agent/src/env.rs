use common::utils::get_from_env_unsafe;

#[derive(Debug, Clone)]
pub struct AgentEnv {
    pub account_id: String,
    pub private_key: String,
    pub providers: Vec<String>,
    pub prompt: String,
    pub max_output_tokens: u64,
    pub budget_atomic: u64,
    pub agent_ens_name: String,
}

impl AgentEnv {
    pub fn from_env() -> Result<Self, String> {
        let providers: String =
            get_from_env_unsafe("PROVIDERS").unwrap_or_else(|_| "http://localhost:4021".into());

        Ok(Self {
            account_id: get_from_env_unsafe("HEDERA_ACCOUNT_ID")?,
            private_key: get_from_env_unsafe("HEDERA_PRIVATE_KEY")?,
            providers: providers
                .split(',')
                .map(|s| s.trim().trim_end_matches('/').to_owned())
                .filter(|s| !s.is_empty())
                .collect(),
            prompt: get_from_env_unsafe("PROMPT")
                .unwrap_or_else(|_| "Explain Hedera's hashgraph consensus in three sentences.".into()),
            max_output_tokens: get_from_env_unsafe("MAX_OUTPUT_TOKENS").unwrap_or(128),
            budget_atomic: get_from_env_unsafe("BUDGET_ATOMIC").unwrap_or(50_000_000),
            agent_ens_name: get_from_env_unsafe("AGENT_ENS_NAME")?,
        })
    }
}
