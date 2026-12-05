use common::utils::get_from_env_unsafe;
use meter::{AssetInfo, PriceModel};
use r402_hedera::chain::{HederaAddress, HederaChainReference, HederaTokenDeployment};
use r402_hedera::{HBAR, USDC};
use url::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MandateMode {
    Mock,
    Ens,
    Off,
}

impl MandateMode {
    #[must_use]
    pub fn from_env() -> Self {
        match get_from_env_unsafe::<String>("MANDATE_MODE")
            .unwrap_or_else(|_| "mock".to_owned())
            .as_str()
        {
            "off" => Self::Off,
            "ens" => Self::Ens,
            _ => Self::Mock,
        }
    }
}

#[derive(Debug, Clone)]
pub struct HcsConfig {
    pub operator_id: String,
    pub operator_key: String,
    pub topic_id: String,
}

#[derive(Debug, Clone)]
pub struct OperatorEnv {
    pub network: String,
    pub operator_id: String,
    pub operator_key: String,
}

impl OperatorEnv {
    pub fn from_env() -> Result<Self, String> {
        Ok(Self {
            network: get_from_env_unsafe("HEDERA_NETWORK").unwrap_or_else(|_| "testnet".into()),
            operator_id: get_from_env_unsafe("HEDERA_OPERATOR_ID")?,
            operator_key: get_from_env_unsafe("HEDERA_OPERATOR_KEY")?,
        })
    }
}

#[derive(Debug, Clone)]
pub struct DripEnv {
    pub agent_account_id: String,
    pub amount_tinybar: i64,
    pub interval_secs: u64,
}

impl DripEnv {
    pub fn from_env() -> Result<Self, String> {
        Ok(Self {
            agent_account_id: get_from_env_unsafe("AGENT_ACCOUNT_ID")?,
            amount_tinybar: get_from_env_unsafe("DRIP_AMOUNT_TINYBAR").unwrap_or(10_000_000),
            interval_secs: get_from_env_unsafe::<u64>("DRIP_INTERVAL_SECS").unwrap_or(300).max(1),
        })
    }
}

fn non_empty(key: &str) -> Option<String> {
    get_from_env_unsafe::<String>(key)
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
}

pub const HF_ROUTER: &str = "https://router.huggingface.co/v1";
pub const HF_DEFAULT_MODEL: &str = "meta-llama/Llama-3.1-8B-Instruct,auto";

fn upstream_from_env() -> Option<Upstream> {
    if let Some(base_url) = non_empty("OPENAI_BASE_URL") {
        return Some(Upstream {
            base_url,
            model: non_empty("OPENAI_MODEL").unwrap_or_else(|| "auto".into()),
            api_key: non_empty("OPENAI_API_KEY"),
        });
    }
    non_empty("HF_TOKEN").map(|token| Upstream {
        base_url: non_empty("HF_BASE_URL").unwrap_or_else(|| HF_ROUTER.into()),
        model: non_empty("HF_MODEL").unwrap_or_else(|| HF_DEFAULT_MODEL.into()),
        api_key: Some(token),
    })
}

fn describe(category: &str) -> &'static str {
    match category {
        "compute" => "Containers, prepaid by the minute and removed when the time runs out",
        "ops" => "Repairs on a running Docker Compose stack, priced per action",
        "data" => "Metered data feed, priced per query",
        _ => "LLM inference, priced per token",
    }
}

#[derive(Debug, Clone)]
pub struct Upstream {
    pub base_url: String,
    pub model: String,
    pub api_key: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub provider: String,
    pub model: String,
    pub port: u16,
    pub base_url: Url,
    pub network: String,
    pub chain: HederaChainReference,
    pub pay_to: String,
    pub pay_to_address: HederaAddress,
    pub asset: AssetInfo,
    pub pricing: PriceModel,
    pub facilitator_url: String,
    pub quote_ttl_secs: u64,
    pub hcs: Option<HcsConfig>,
    pub upstream: Option<Upstream>,
    pub category: String,
    pub description: String,
    pub tree_asset: AssetInfo,
    pub mirror_url: String,
}

fn asset_for(kind: &str, chain: HederaChainReference) -> Result<AssetInfo, String> {
    match kind.to_lowercase().as_str() {
        "hbar" => Ok(AssetInfo {
            id: "0.0.0".into(),
            symbol: "HBAR".into(),
            decimals: 8,
        }),
        "usdc" => {
            let deployment =
                USDC::on(chain).ok_or_else(|| "no USDC deployment for this network".to_owned())?;
            Ok(AssetInfo {
                id: deployment.address.to_string(),
                symbol: "USDC".into(),
                decimals: deployment.decimals,
            })
        }
        other => Err(format!("asset must be hbar or usdc, got {other}")),
    }
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        let network: String =
            get_from_env_unsafe("HEDERA_NETWORK").unwrap_or_else(|_| "testnet".into());
        let (chain, caip2) = match network.as_str() {
            "testnet" | "hedera:testnet" => (HederaChainReference::Testnet, "hedera:testnet"),
            "mainnet" | "hedera:mainnet" => (HederaChainReference::Mainnet, "hedera:mainnet"),
            other => return Err(format!("HEDERA_NETWORK must be testnet or mainnet, got {other}")),
        };

        let asset_kind: String = get_from_env_unsafe("PAYMENT_ASSET").unwrap_or_else(|_| "usdc".into());
        let asset = asset_for(&asset_kind, chain).map_err(|e| format!("PAYMENT_ASSET: {e}"))?;
        let tree_kind: String = get_from_env_unsafe("MANDATE_ASSET").unwrap_or_else(|_| "usdc".into());
        let tree_asset = asset_for(&tree_kind, chain).map_err(|e| format!("MANDATE_ASSET: {e}"))?;

        let defaults = default_pricing(asset.decimals);
        let pricing = PriceModel {
            per_1k_input: get_from_env_unsafe("INPUT_PRICE_PER_1K").unwrap_or(defaults.per_1k_input),
            per_1k_output: get_from_env_unsafe("OUTPUT_PRICE_PER_1K")
                .unwrap_or(defaults.per_1k_output),
            minimum: get_from_env_unsafe("MIN_PAYMENT").unwrap_or(defaults.minimum),
        };

        let category: String = get_from_env_unsafe::<String>("SERVICE_CATEGORY")
            .map(|c| c.trim().to_lowercase())
            .unwrap_or_else(|_| "inference".into());

        let port: u16 = get_from_env_unsafe("PORT").unwrap_or(4021);
        let base_url: String = get_from_env_unsafe("BASE_URL")
            .unwrap_or_else(|_| format!("http://localhost:{port}"));

        let hcs = match (
            get_from_env_unsafe::<String>("HEDERA_OPERATOR_ID"),
            get_from_env_unsafe::<String>("HEDERA_OPERATOR_KEY"),
            get_from_env_unsafe::<String>("HCS_TOPIC_ID"),
        ) {
            (Ok(operator_id), Ok(operator_key), Ok(topic_id)) => Some(HcsConfig {
                operator_id,
                operator_key,
                topic_id,
            }),
            _ => None,
        };

        let pay_to: String = get_from_env_unsafe("PAYMENT_ACCOUNT_ID").map_err(|e| {
            format!("PAYMENT_ACCOUNT_ID is required (the account payments credit): {e}")
        })?;

        let upstream = upstream_from_env();

        Ok(Self {
            provider: get_from_env_unsafe("PROVIDER_NAME").unwrap_or_else(|_| "provider-a".into()),
            model: upstream.as_ref().map_or_else(
                || get_from_env_unsafe("MODEL").unwrap_or_else(|_| "echo-1".into()),
                |u| u.model.split(',').next().unwrap_or_default().trim().to_owned(),
            ),
            port,
            base_url: Url::parse(&base_url).map_err(|e| format!("BASE_URL must be a valid URL: {e}"))?,
            network: caip2.to_owned(),
            chain,
            pay_to: pay_to.clone(),
            pay_to_address: pay_to
                .parse()
                .map_err(|e| format!("PAYMENT_ACCOUNT_ID: {e}"))?,
            asset,
            pricing,
            facilitator_url: get_from_env_unsafe("FACILITATOR_URL").unwrap_or_else(|_| {
                if matches!(chain, HederaChainReference::Mainnet) {
                    "https://api.blocky402.com".into()
                } else {
                    "https://api.testnet.blocky402.com".into()
                }
            }),
            quote_ttl_secs: get_from_env_unsafe("QUOTE_TTL_SECS").unwrap_or(180),
            hcs,
            upstream,
            description: get_from_env_unsafe("SERVICE_DESCRIPTION")
                .unwrap_or_else(|_| describe(&category).to_owned()),
            category,
            tree_asset,
            mirror_url: get_from_env_unsafe("MIRROR_URL").unwrap_or_else(|_| {
                if matches!(chain, HederaChainReference::Mainnet) {
                    "https://mainnet-public.mirrornode.hedera.com".into()
                } else {
                    "https://testnet.mirrornode.hedera.com".into()
                }
            }),
        })
    }

    #[must_use]
    pub fn deployment(&self) -> &'static HederaTokenDeployment {
        let mainnet = matches!(self.chain, HederaChainReference::Mainnet);
        match (self.asset.id.as_str(), mainnet) {
            ("0.0.0", true) => HBAR::hedera(),
            ("0.0.0", false) => HBAR::hedera_testnet(),
            (_, true) => USDC::hedera(),
            (_, false) => USDC::hedera_testnet(),
        }
    }

    #[must_use]
    pub fn quote_url(&self) -> String {
        format!("{}v1/quote", self.base_url)
    }

    #[must_use]
    pub fn infer_url(&self) -> String {
        format!("{}v1/infer", self.base_url)
    }
}

#[must_use]
pub fn default_pricing(decimals: u8) -> PriceModel {
    let unit = 10u64.pow(u32::from(decimals));
    PriceModel {
        per_1k_input: unit / 1_000,
        per_1k_output: unit * 4 / 1_000,
        minimum: unit / 10_000,
    }
}

#[cfg(test)]
mod pricing_tests {
    use super::default_pricing;

    #[test]
    fn hbar_defaults_are_unchanged() {
        let p = default_pricing(8);
        assert_eq!((p.per_1k_input, p.per_1k_output, p.minimum), (100_000, 400_000, 10_000));
    }

    #[test]
    fn usdc_defaults_carry_the_same_human_prices() {
        let p = default_pricing(6);
        assert_eq!((p.per_1k_input, p.per_1k_output, p.minimum), (1_000, 4_000, 100));
    }
}
