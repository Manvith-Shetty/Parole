use anyhow::{Context, Result};
use common::hedera_wallet::GeneratedWallet;
use hedera::PublicKey;

fn main() -> Result<()> {
    dotenvy::dotenv().ok();
    tokio::runtime::Runtime::new()?.block_on(run())
}

async fn run() -> Result<()> {
    let network = std::env::var("HEDERA_NETWORK").unwrap_or_else(|_| "testnet".into());
    let keys = mandate::KeyFile::from_env()?;
    let wallet = GeneratedWallet::new(
        keys.secret(mandate::keys::HEDERA).as_slice(),
        &network,
        std::env::var("MIRROR_URL").ok(),
        std::env::var("HEDERA_USDC").ok(),
    )?;
    wallet.refresh().await?;
    let also = std::env::var("ALSO_SUBMIT_KEYS")
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|k| !k.is_empty())
        .map(|k| PublicKey::from_str_der(k).with_context(|| format!("bad public key {k}")))
        .collect::<Result<Vec<_>>>()?;
    let topic_id = gateway::hcs::create_topic(&wallet, &also).await?;
    let explorer = if network.contains("mainnet") { "mainnet" } else { "testnet" };
    println!("HCS_TOPIC_ID={topic_id}");
    println!("https://hashscan.io/{explorer}/topic/{topic_id}");
    Ok(())
}
