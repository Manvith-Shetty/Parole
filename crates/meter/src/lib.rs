use serde::{Deserialize, Serialize};

#[must_use]
pub fn count_tokens(text: &str) -> u64 {
    let by_chars = text.chars().count().div_ceil(4) as u64;
    let by_words = text.split_whitespace().count() as u64;
    by_chars.max(by_words).max(1)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssetInfo {
    pub id: String,
    pub symbol: String,
    pub decimals: u8,
}

impl AssetInfo {
    #[must_use]
    pub fn format(&self, atomic: u64) -> String {
        let scale = 10u64.pow(u32::from(self.decimals));
        let whole = atomic / scale;
        let frac = atomic % scale;
        format!(
            "{whole}.{frac:0width$} {sym}",
            width = self.decimals as usize,
            sym = self.symbol
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PriceModel {
    pub per_1k_input: u64,
    pub per_1k_output: u64,
    pub minimum: u64,
}

impl PriceModel {
    #[must_use]
    pub fn quote(&self, input_tokens: u64, max_output_tokens: u64) -> u64 {
        let input = input_tokens.saturating_mul(self.per_1k_input) / 1000;
        let output = max_output_tokens.saturating_mul(self.per_1k_output) / 1000;
        input.saturating_add(output).max(self.minimum)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServiceManifest {
    pub provider: String,
    pub model: String,
    pub base_url: String,
    pub quote_url: String,
    pub infer_url: String,
    pub network: String,
    pub pay_to: String,
    pub asset: AssetInfo,
    pub pricing: PriceModel,
    pub facilitator: String,
    pub receipts_topic: Option<String>,
    pub x402_version: u8,
    #[serde(default = "default_category")]
    pub category: String,
    #[serde(default)]
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compute: Option<ComputeOffer>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ops: Option<OpsOffer>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpsOffer {
    pub project: String,
    pub per_action: u64,
    pub actions: Vec<String>,
    pub services: Vec<String>,
    #[serde(default)]
    pub topology: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OpsAction {
    pub action: String,
    pub service: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServiceHealth {
    pub name: String,
    pub state: String,
    #[serde(default)]
    pub health: String,
    #[serde(default)]
    pub status: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub logs: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Probe {
    pub url: String,
    pub status: Option<u16>,
    pub ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InfraHealth {
    pub project: String,
    pub healthy: bool,
    pub services: Vec<ServiceHealth>,
    pub probe: Probe,
    pub problems: Vec<String>,
    pub checked_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpsResult {
    pub action: String,
    pub service: String,
    pub command: String,
    pub output: String,
    pub health: InfraHealth,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComputeOffer {
    pub per_minute: u64,
    pub max_minutes: u64,
    pub images: Vec<String>,
    pub limits: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct JobSpec {
    #[serde(default)]
    pub image: String,
    #[serde(default)]
    pub command: String,
    pub minutes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extend: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComputeResource {
    pub id: String,
    pub name: String,
    pub agent: String,
    pub image: String,
    pub command: String,
    pub started_at: String,
    pub expires_at: String,
    pub status: String,
    pub paid_by: Vec<String>,
    #[serde(default)]
    pub logs: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComputeEvent {
    pub kind: String,
    pub provider: String,
    pub resource: String,
    pub agent: String,
    pub reason: String,
    pub at: String,
}

fn default_category() -> String {
    "inference".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServiceAnnouncement {
    pub kind: String,
    pub provider: String,
    pub category: String,
    pub model: String,
    pub base_url: String,
    pub network: String,
    pub asset: String,
    pub pricing: PriceModel,
    pub announced_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub per_minute: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuoteRequest {
    pub prompt: String,
    #[serde(default = "default_max_output")]
    pub max_output_tokens: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job: Option<JobSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<OpsAction>,
}

fn default_max_output() -> u64 {
    256
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuoteResponse {
    pub quote_id: String,
    pub provider: String,
    pub model: String,
    pub input_tokens: u64,
    pub max_output_tokens: u64,
    pub amount: u64,
    pub asset: AssetInfo,
    pub network: String,
    pub infer_url: String,
    pub expires_in_secs: u64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InferResponse {
    pub quote_id: String,
    pub provider: String,
    pub model: String,
    pub completion: String,
    pub usage: Usage,
    pub charged: u64,
    pub unused_output_credit: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource: Option<ComputeResource>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ops: Option<OpsResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MandateHop {
    pub name: String,
    pub budget: u64,
    pub expires_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Receipt {
    pub kind: String,
    pub provider: String,
    pub quote_id: String,
    pub payer: String,
    pub pay_to: String,
    pub amount: u64,
    pub asset: String,
    pub network: String,
    pub transaction_id: String,
    pub usage: Usage,
    pub settled_at: String,
    #[serde(default)]
    pub mandate_path: Vec<MandateHop>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Refusal {
    pub kind: String,
    pub provider: String,
    pub quote_id: String,
    pub agent: String,
    pub amount: u64,
    pub asset: String,
    pub network: String,
    pub blocked_by: String,
    pub violation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u64>,
    pub reason: String,
    pub refused_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn longer_prompts_cost_more() {
        let model = PriceModel {
            per_1k_input: 1_000_000,
            per_1k_output: 4_000_000,
            minimum: 100_000,
        };
        let short = model.quote(count_tokens("hello"), 16);
        let long = model.quote(count_tokens(&"hello ".repeat(500)), 16);
        assert!(long > short, "metering must scale with prompt length");
    }

    #[test]
    fn minimum_is_a_floor_not_a_flat_fee() {
        let model = PriceModel {
            per_1k_input: 1_000_000,
            per_1k_output: 4_000_000,
            minimum: 100_000,
        };
        assert_eq!(model.quote(1, 0), 100_000);
        assert!(model.quote(10_000, 1_000) > 100_000);
    }

    #[test]
    fn amounts_render_with_asset_decimals() {
        let hbar = AssetInfo {
            id: "0.0.0".into(),
            symbol: "HBAR".into(),
            decimals: 8,
        };
        assert_eq!(hbar.format(123_456_789), "1.23456789 HBAR");
    }
}
