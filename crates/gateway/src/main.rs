use std::sync::Arc;

use anyhow::{Context, Result};
use axum::Router;
use axum::routing::{get, post};
use gateway::env::{Config, MandateMode};
use gateway::hcs::{self, ReceiptHook, ReceiptLog};
use gateway::compute::Broker;
use common::models::ModelPicker;
use gateway::ops::Ops;
use gateway::ledger::SpendLedger;
use gateway::mandate_guard::{self, AnyResolver};
use gateway::quotes::QuoteStore;
use gateway::routes::{self, AppState};
use r402_facilitator::FacilitatorClient;
use r402_hedera::HederaExact;
use r402_http::server::X402Middleware;
use r402_server::ResourceServer;

#[tokio::main]
async fn main() -> Result<()> {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,gateway=debug".into()),
        )
        .init();

    let mut cfg = Config::from_env().map_err(|e| anyhow::anyhow!(e))?;

    let models = cfg
        .upstream
        .as_ref()
        .map(|u| Arc::new(ModelPicker::new(&u.base_url, u.api_key.clone(), &u.model)));
    if let Some(models) = &models {
        match models.resolve(&[]).await {
            Ok(model) => cfg.model = model,
            Err(error) => tracing::warn!(%error, "no model answered yet; requests will keep trying"),
        }
    }
    let cfg = Arc::new(cfg);
    let quotes = Arc::new(QuoteStore::new(cfg.quote_ttl_secs));
    let receipts = Arc::new(ReceiptLog::default());

    let mandate_mode = MandateMode::from_env();
    anyhow::ensure!(
        !(cfg.network.contains("mainnet") && mandate_mode == MandateMode::Mock),
        "refusing to run mock mandates on mainnet; set MANDATE_MODE=ens (or off for an unguarded provider)"
    );
    let (mandate, mandate_mock) = match mandate_mode {
        MandateMode::Off => (None, None),
        MandateMode::Ens => {
            let resolver = mandate::from_env().map_err(|e| anyhow::anyhow!(e))?;
            let guard = mandate::MandateGuard::new(AnyResolver::Ens(resolver));
            (Some(Arc::new(guard)), None)
        }
        MandateMode::Mock => {
            let mock = Arc::new(mandate::MockResolver::new());
            let guard = mandate::MandateGuard::new(AnyResolver::Mock(Arc::clone(&mock)));
            (Some(Arc::new(guard)), Some(mock))
        }
    };
    tracing::info!(mode = ?mandate_mode, "mandate guard configured");

    mandate::keys::refuse_raw_keys()?;
    let keys = mandate::KeyFile::from_env()?;
    let wallet = Arc::new(common::hedera_wallet::GeneratedWallet::new(
        keys.secret(mandate::keys::HEDERA).as_slice(),
        &cfg.network,
        std::env::var("MIRROR_URL").ok(),
        std::env::var("HEDERA_USDC").ok(),
    )?);
    wallet.spawn_watch("gateway");
    tracing::info!(wallet = %wallet.describe(), file = %keys.path().display(), "gateway Hedera wallet (pays for HCS messages)");

    let hcs_tx = match &cfg.hcs {
        Some(hcs_cfg) => {
            let tx = hcs::spawn_publisher(Arc::clone(&wallet), hcs_cfg)?;
            tracing::info!(topic = %hcs_cfg.topic_id, "publishing receipts and refusals to HCS");
            Some(tx)
        }
        None => {
            tracing::warn!(
                "HCS receipts disabled; create a topic from the dashboard (Wallets) and set HCS_TOPIC_ID"
            );
            None
        }
    };

    let broker = Broker::from_env(
        &cfg.provider,
        10_u64.pow(u32::from(cfg.asset.decimals)) / 5_000,
        hcs_tx.clone(),
    )
    .map(Arc::new);
    if let Some(broker) = &broker {
        broker.adopt().await;
        tracing::info!(offer = ?broker.offer(), "selling compute (Docker)");
    }

    let ops = Ops::from_env(10_u64.pow(u32::from(cfg.asset.decimals)) / 2_000)
        .await?
        .map(Arc::new);
    if let Some(ops) = &ops {
        match ops.up().await {
            Ok(_) => tracing::info!(offer = ?ops.offer(), "selling repairs on the stack (it's up)"),
            Err(error) => tracing::warn!(%error, "could not bring the stack up"),
        }
    }

    if let Some(tx) = &hcs_tx
        && let Err(error) = tx.send(hcs::HcsMessage::Announce(hcs::announcement(
            &cfg,
            broker.as_ref().map(|b| b.offer().per_minute),
        )))
    {
        tracing::warn!(%error, "could not queue the service announcement");
    }

    let ledger = Arc::new(SpendLedger::new(
        &cfg.mirror_url,
        cfg.hcs.as_ref().map(|h| h.topic_id.clone()),
        &cfg.tree_asset.id,
    ));

    let facilitator = FacilitatorClient::try_from(cfg.facilitator_url.as_str())
        .context("FACILITATOR_URL is not a usable facilitator base URL")?;
    let resource_server = ResourceServer::new(Arc::new(facilitator))
        .with_scheme("hedera:*".parse()?, HederaExact)
        .with_hook(ReceiptHook::new(
            &cfg,
            Arc::clone(&quotes),
            Arc::clone(&receipts),
            hcs_tx.clone(),
            Arc::clone(&ledger),
        )
        .with_broker(broker.clone()));

    let x402 = X402Middleware::from_resource_server(resource_server)
        .with_base_url(cfg.base_url.clone());

    let price_cfg = Arc::clone(&cfg);
    let price_quotes = Arc::clone(&quotes);
    let paid_layer = x402
        .with_dynamic_price(move |_headers, uri, _base| {
            let cfg = Arc::clone(&price_cfg);
            let quotes = Arc::clone(&price_quotes);
            let query = uri.query().unwrap_or_default().to_owned();
            async move {
                let Some(id) = quote_id_from_query(&query) else {
                    return Vec::new();
                };
                let Some(amount) = quotes.price_of(&id) else {
                    return Vec::new();
                };
                vec![HederaExact::price_tag(
                    cfg.pay_to_address.clone(),
                    cfg.deployment().amount(amount),
                )]
            }
        })?
        .with_description(cfg.description.clone());

    let state = AppState {
        config: Arc::clone(&cfg),
        quotes,
        receipts,
        hcs: hcs_tx,
        mandate,
        mandate_mock,
        ledger,
        broker: broker.clone(),
        ops,
        models,
        wallet,
    };

    if let Some(broker) = broker {
        broker.spawn_reaper(state.mandate.clone(), std::time::Duration::from_secs(20));
    }

    let mut app = Router::new()
        .route("/.well-known/x402", get(routes::manifest))
        .route("/v1/quote", post(routes::quote))
        .route("/v1/receipts", get(routes::receipts))
        .route("/v1/refusals", get(routes::refusals))
        .route("/v1/authorize", post(routes::authorize))
        .route("/v1/resources", get(routes::resources))
        .route("/v1/spent", get(routes::spent))
        .route("/v1/wallet", get(routes::wallet))
        .route("/v1/ops/health", get(routes::ops_health))
        .route("/v1/ops/scenarios", get(routes::ops_scenarios))
        .route(
            "/v1/infer",
            post(routes::infer).layer(paid_layer).layer(
                axum::middleware::from_fn_with_state(state.clone(), mandate_guard::gate),
            ),
        );

    let mut admin = Router::new()
        .route("/v1/resources/{id}/stop", post(routes::stop_resource))
        .route("/v1/ops/chaos", post(routes::ops_chaos))
        .route("/v1/admin/topic", post(routes::create_topic));
    if state.mandate_mock.is_some() {
        admin = admin
            .route("/v1/mandate/seed", post(routes::mandate_seed))
            .route("/v1/mandate/revoke", post(routes::mandate_revoke))
            .route("/v1/mandate/quarantine", post(routes::mandate_quarantine));
    }
    app = app.merge(admin.route_layer(axum::middleware::from_fn_with_state(state.clone(), routes::admin_only)));

    let app = app.with_state(state);

    let addr = format!("0.0.0.0:{}", cfg.port);
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .with_context(|| format!("binding {addr}"))?;

    tracing::info!(
        provider = %cfg.provider,
        model = %cfg.model,
        network = %cfg.network,
        pay_to = %cfg.pay_to,
        facilitator = %cfg.facilitator_url,
        "listening on http://{addr}"
    );
    tracing::info!(
        "pricing: {} per 1k input, {} per 1k output, {} minimum",
        cfg.asset.format(cfg.pricing.per_1k_input),
        cfg.asset.format(cfg.pricing.per_1k_output),
        cfg.asset.format(cfg.pricing.minimum),
    );

    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
        .context("server error")
}

fn quote_id_from_query(query: &str) -> Option<String> {
    query.split('&').find_map(|pair| {
        pair.strip_prefix("quote=")
            .filter(|v| !v.is_empty())
            .map(ToOwned::to_owned)
    })
}

#[cfg(test)]
mod tests {
    use super::quote_id_from_query;

    #[test]
    fn reads_the_quote_id_from_a_query_string() {
        assert_eq!(quote_id_from_query("quote=abc"), Some("abc".to_owned()));
        assert_eq!(quote_id_from_query("x=1&quote=abc"), Some("abc".to_owned()));
        assert_eq!(quote_id_from_query("quote="), None);
        assert_eq!(quote_id_from_query(""), None);
    }
}
