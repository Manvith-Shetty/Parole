use std::str::FromStr;
use std::time::Duration;

use anyhow::{Context, Result};
use common::hedera_wallet::GeneratedWallet;
use gateway::env::DripEnv;
use hedera::{AccountId, Hbar, ScheduleCreateTransaction, TransferTransaction};

fn main() -> Result<()> {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,allowance_drip=debug".into()),
        )
        .init();
    tokio::runtime::Runtime::new()?.block_on(run())
}

async fn run() -> Result<()> {
    let network = std::env::var("HEDERA_NETWORK").unwrap_or_else(|_| "testnet".into());
    let drip = DripEnv::from_env().map_err(|e| anyhow::anyhow!(e))?;
    let keys = mandate::KeyFile::from_env()?;
    let wallet = GeneratedWallet::new(
        keys.secret(mandate::keys::HEDERA).as_slice(),
        &network,
        std::env::var("MIRROR_URL").ok(),
        std::env::var("HEDERA_USDC").ok(),
    )?;
    wallet.refresh().await?;
    let operator_id = wallet.ready_account().ok_or_else(|| anyhow::anyhow!(wallet.not_ready_message()))?;
    let client = wallet.client().context("no Hedera account")?;
    let agent = AccountId::from_str(&drip.agent_account_id)
        .context("invalid AGENT_ACCOUNT_ID")?;

    let amount = Hbar::from_tinybars(drip.amount_tinybar);
    let explorer = if network.contains("mainnet") {
        "mainnet"
    } else {
        "testnet"
    };

    tracing::info!(
        %operator_id, %agent, %amount, interval_secs = drip.interval_secs,
        "starting allowance drip"
    );

    let mut ticks = tokio::time::interval(Duration::from_secs(drip.interval_secs));
    loop {
        ticks.tick().await;

        let mut transfer = TransferTransaction::new();
        transfer
            .hbar_transfer(operator_id, -amount)
            .hbar_transfer(agent, amount);

        let mut schedule = ScheduleCreateTransaction::new();
        schedule
            .scheduled_transaction(transfer)
            .schedule_memo(format!("Parole allowance drip -> {agent}"));

        match schedule.execute(&client).await {
            Ok(response) => match response.get_receipt(&client).await {
                Ok(receipt) => {
                    if let Some(schedule_id) = receipt.schedule_id {
                        tracing::info!(
                            %schedule_id, %agent, %amount,
                            url = %format_args!("https://hashscan.io/{explorer}/schedule/{schedule_id}"),
                            "allowance drip scheduled"
                        );
                    } else {
                        tracing::warn!("schedule created but receipt carried no schedule id");
                    }
                }
                Err(error) => tracing::warn!(%error, "allowance drip schedule did not reach consensus"),
            },
            Err(error) => tracing::warn!(%error, "allowance drip schedule submit failed"),
        }
    }
}
