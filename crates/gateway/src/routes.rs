use std::sync::Arc;

use axum::Json;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use mandate::{MandateGuard, MandateNode, MockResolver};
use meter::{
    InferResponse, QuoteRequest, QuoteResponse, Receipt, Refusal, ServiceManifest, Usage,
    count_tokens,
};
use serde::Deserialize;
use time::{Duration, OffsetDateTime};

use crate::env::Config;
use crate::hcs::{HcsMessage, ReceiptLog};
use crate::inference;
use crate::compute::Broker;
use crate::ops::{Ops, SCENARIOS};
use crate::ledger::SpendLedger;
use crate::mandate_guard::{self, AnyResolver};
use crate::quotes::QuoteStore;

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub quotes: Arc<QuoteStore>,
    pub receipts: Arc<ReceiptLog>,
    pub hcs: Option<tokio::sync::mpsc::UnboundedSender<HcsMessage>>,
    pub mandate: Option<Arc<MandateGuard<AnyResolver>>>,
    pub mandate_mock: Option<Arc<MockResolver>>,
    pub ledger: Arc<SpendLedger>,
    pub broker: Option<Arc<Broker>>,
    pub ops: Option<Arc<Ops>>,
    pub ai: Arc<common::ai::AiStore>,
    pub wallet: Arc<common::hedera_wallet::GeneratedWallet>,
}

impl AppState {
    #[must_use]
    pub fn model(&self) -> String {
        self.ai.llm().map(|l| l.current()).filter(|m| !m.is_empty() && m != "auto").unwrap_or_else(|| self.config.model.clone())
    }
}

pub async fn wallet(State(state): State<AppState>) -> Json<serde_json::Value> {
    Json(serde_json::json!({ "hedera": state.wallet.describe(), "topic": state.config.hcs.as_ref().map(|h| h.topic_id.clone()) }))
}

#[derive(serde::Deserialize)]
pub struct TopicBody {
    #[serde(default)]
    pub also: Vec<String>,
}

pub async fn create_topic(State(state): State<AppState>, Json(body): Json<TopicBody>) -> Response {
    let mut also = Vec::new();
    for raw in &body.also {
        match hedera::PublicKey::from_str_der(raw.trim()) {
            Ok(key) => also.push(key),
            Err(e) => return error(StatusCode::BAD_REQUEST, &format!("bad public key {raw}: {e}")),
        }
    }
    match crate::hcs::create_topic(&state.wallet, &also).await {
        Ok(topic) => Json(serde_json::json!({ "topic": topic.to_string() })).into_response(),
        Err(e) => error(StatusCode::CONFLICT, &format!("{e:#}")),
    }
}

pub(crate) fn error(status: StatusCode, message: &str) -> Response {
    (status, Json(serde_json::json!({ "error": message }))).into_response()
}

pub async fn manifest(State(state): State<AppState>) -> Json<ServiceManifest> {
    let cfg = &state.config;
    Json(ServiceManifest {
        provider: cfg.provider.clone(),
        model: state.model(),
        base_url: cfg.base_url.to_string(),
        quote_url: cfg.quote_url(),
        infer_url: cfg.infer_url(),
        network: cfg.network.clone(),
        pay_to: cfg.pay_to.clone(),
        asset: cfg.asset.clone(),
        pricing: cfg.pricing,
        facilitator: cfg.facilitator_url.clone(),
        receipts_topic: cfg.hcs.as_ref().map(|h| h.topic_id.clone()),
        x402_version: 2,
        category: cfg.category.clone(),
        description: cfg.description.clone(),
        compute: state.broker.as_ref().map(|b| b.offer().clone()),
        ops: state.ops.as_ref().map(|o| o.offer().clone()),
    })
}

pub async fn quote(State(state): State<AppState>, Json(body): Json<QuoteRequest>) -> Response {
    if let Some(ops) = &state.ops {
        let Some(action) = body.action else {
            return error(StatusCode::BAD_REQUEST, "this provider sells repairs; send an action {action, service}");
        };
        let amount = match ops.price(&action) {
            Ok(amount) => amount,
            Err(reason) => return error(StatusCode::BAD_REQUEST, &reason),
        };
        let cfg = &state.config;
        let quote_id = uuid::Uuid::new_v4().to_string();
        state.quotes.insert_action(quote_id.clone(), action, amount);
        return Json(QuoteResponse {
            infer_url: format!("{}?quote={quote_id}", cfg.infer_url()),
            quote_id,
            provider: cfg.provider.clone(),
            model: state.model(),
            input_tokens: 0,
            max_output_tokens: 0,
            amount,
            asset: cfg.asset.clone(),
            network: cfg.network.clone(),
            expires_in_secs: cfg.quote_ttl_secs,
        })
        .into_response();
    }

    if let Some(broker) = &state.broker {
        let Some(job) = body.job else {
            return error(StatusCode::BAD_REQUEST, "this provider sells compute; send a job {image, command, minutes}");
        };
        let amount = match broker.price(&job).await {
            Ok(amount) => amount,
            Err(reason) => return error(StatusCode::BAD_REQUEST, &reason),
        };
        let cfg = &state.config;
        let quote_id = uuid::Uuid::new_v4().to_string();
        let minutes = job.minutes;
        state.quotes.insert_job(quote_id.clone(), job, amount);
        return Json(QuoteResponse {
            infer_url: format!("{}?quote={quote_id}", cfg.infer_url()),
            quote_id,
            provider: cfg.provider.clone(),
            model: state.model(),
            input_tokens: 0,
            max_output_tokens: minutes,
            amount,
            asset: cfg.asset.clone(),
            network: cfg.network.clone(),
            expires_in_secs: cfg.quote_ttl_secs,
        })
        .into_response();
    }

    if body.prompt.trim().is_empty() {
        return error(StatusCode::BAD_REQUEST, "prompt must not be empty");
    }
    let max_output_tokens = body.max_output_tokens.clamp(1, 4096);

    let cfg = &state.config;
    let input_tokens = count_tokens(&body.prompt);
    let amount = cfg.pricing.quote(input_tokens, max_output_tokens);
    let quote_id = uuid::Uuid::new_v4().to_string();

    state.quotes.insert(
        quote_id.clone(),
        body.prompt,
        max_output_tokens,
        amount,
    );

    Json(QuoteResponse {
        infer_url: format!("{}?quote={quote_id}", cfg.infer_url()),
        quote_id,
        provider: cfg.provider.clone(),
        model: state.model(),
        input_tokens,
        max_output_tokens,
        amount,
        asset: cfg.asset.clone(),
        network: cfg.network.clone(),
        expires_in_secs: cfg.quote_ttl_secs,
    })
    .into_response()
}

#[derive(Debug, Deserialize)]
pub struct InferQuery {
    pub quote: Option<String>,
    pub agent: Option<String>,
}

pub async fn infer(State(state): State<AppState>, Query(query): Query<InferQuery>) -> Response {
    let Some(quote_id) = query.quote else {
        return error(StatusCode::BAD_REQUEST, "missing ?quote=<id>");
    };

    let quote = match state.quotes.redeem(&quote_id) {
        Ok(quote) => quote,
        Err(reason) => return error(StatusCode::BAD_REQUEST, reason.message()),
    };

    let cfg = &state.config;

    if let Some(action) = &quote.action {
        let Some(ops) = &state.ops else {
            return error(StatusCode::BAD_GATEWAY, "ops backend unavailable");
        };
        return match ops.execute(action).await {
            Ok(result) => {
                state.quotes.record_resource(&quote_id, format!("{} {}", action.action, action.service));
                state.quotes.record_usage(&quote_id, Usage { input_tokens: 0, output_tokens: 0 });
                let what = format!(
                    "Ran `{}`. The stack is {}.",
                    result.command,
                    if result.health.healthy { "healthy again".to_owned() } else { format!("still failing: {}", result.health.problems.join("; ")) }
                );
                Json(InferResponse {
                    quote_id,
                    provider: cfg.provider.clone(),
                    model: state.model(),
                    completion: what,
                    usage: Usage { input_tokens: 0, output_tokens: 0 },
                    charged: quote.amount,
                    unused_output_credit: 0,
                    resource: None,
                    ops: Some(result),
                })
                .into_response()
            }
            Err(error_) => {
                tracing::error!(%error_, "repair failed");
                error(StatusCode::BAD_GATEWAY, &format!("repair failed: {error_:#}"))
            }
        };
    }

    if let Some(job) = &quote.job {
        let Some(broker) = &state.broker else {
            return error(StatusCode::BAD_GATEWAY, "compute backend unavailable");
        };
        let agent = query.agent.clone().unwrap_or_default();
        return match broker.provision(&agent, &quote_id, job).await {
            Ok(resource) => {
                state.quotes.record_resource(&quote_id, resource.id.clone());
                state.quotes.record_usage(&quote_id, Usage { input_tokens: 0, output_tokens: 0 });
                let what = if job.extend.is_some() {
                    format!("Extended {} by {} min; it now runs until {}.", resource.name, job.minutes, resource.expires_at)
                } else {
                    format!(
                        "Started {} ({}) for {} min. It is torn down at {} unless more time is paid for.",
                        resource.name, resource.image, job.minutes, resource.expires_at
                    )
                };
                Json(InferResponse {
                    quote_id,
                    provider: cfg.provider.clone(),
                    model: state.model(),
                    completion: what,
                    usage: Usage { input_tokens: 0, output_tokens: 0 },
                    charged: quote.amount,
                    unused_output_credit: 0,
                    resource: Some(resource),
                    ops: None,
                })
                .into_response()
            }
            Err(error_) => {
                tracing::error!(%error_, "provisioning failed");
                error(StatusCode::BAD_GATEWAY, &format!("compute backend failed: {error_:#}"))
            }
        };
    }

    let llm = state.ai.llm();
    let completion = match inference::run(
        llm.as_deref(),
        &cfg.model,
        &quote.prompt,
        quote.max_output_tokens,
    )
    .await
    {
        Ok(completion) => completion,
        Err(error_) => {
            tracing::error!(%error_, "inference failed");
            return error(StatusCode::BAD_GATEWAY, "model backend unavailable");
        }
    };

    state.quotes.record_usage(&quote_id, completion.usage);

    let unused = quote
        .max_output_tokens
        .saturating_sub(completion.usage.output_tokens)
        .saturating_mul(cfg.pricing.per_1k_output)
        / 1000;

    Json(InferResponse {
        quote_id,
        provider: cfg.provider.clone(),
        model: completion.model,
        completion: completion.text,
        usage: Usage {
            input_tokens: completion.usage.input_tokens,
            output_tokens: completion.usage.output_tokens,
        },
        charged: quote.amount,
        unused_output_credit: unused,
        resource: None,
        ops: None,
    })
    .into_response()
}

pub async fn receipts(State(state): State<AppState>) -> Json<Vec<Receipt>> {
    Json(state.receipts.snapshot())
}

pub async fn refusals(State(state): State<AppState>) -> Json<Vec<Refusal>> {
    Json(state.receipts.refusals())
}

pub async fn resources(State(state): State<AppState>) -> Response {
    match &state.broker {
        Some(broker) => Json(broker.list().await).into_response(),
        None => error(StatusCode::NOT_FOUND, "this provider doesn't sell compute"),
    }
}

pub async fn stop_resource(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Response {
    let Some(broker) = &state.broker else {
        return error(StatusCode::NOT_FOUND, "this provider doesn't sell compute");
    };
    match broker.stop(&id, "stopped").await {
        Ok(()) => Json(serde_json::json!({ "stopped": id })).into_response(),
        Err(e) => error(StatusCode::NOT_FOUND, &e.to_string()),
    }
}

pub async fn ops_health(State(state): State<AppState>) -> Response {
    match &state.ops {
        Some(ops) => Json(ops.health().await).into_response(),
        None => error(StatusCode::NOT_FOUND, "this provider doesn't run a stack"),
    }
}

#[derive(Debug, Deserialize)]
pub struct ChaosRequest {
    pub scenario: String,
}

pub async fn ops_chaos(State(state): State<AppState>, Json(body): Json<ChaosRequest>) -> Response {
    let Some(ops) = &state.ops else {
        return error(StatusCode::NOT_FOUND, "this provider doesn't run a stack");
    };
    if !ops.chaos_enabled() {
        return error(StatusCode::FORBIDDEN, "chaos is off (OPS_CHAOS=0)");
    }
    match ops.chaos(&body.scenario).await {
        Ok(command) => Json(serde_json::json!({ "scenario": body.scenario, "ran": command })).into_response(),
        Err(e) => error(StatusCode::BAD_REQUEST, &format!("{e:#}")),
    }
}

pub async fn ops_scenarios(State(state): State<AppState>) -> Response {
    let enabled = state.ops.as_ref().is_some_and(|o| o.chaos_enabled());
    Json(serde_json::json!({
        "enabled": enabled,
        "scenarios": SCENARIOS.iter().map(|(id, label)| serde_json::json!({ "id": id, "label": label })).collect::<Vec<_>>(),
    }))
    .into_response()
}

static ADMIN_TOKEN: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();

fn admin_token() -> Option<&'static str> {
    ADMIN_TOKEN
        .get_or_init(|| std::env::var("ADMIN_TOKEN").ok().map(|t| t.trim().to_owned()).filter(|t| !t.is_empty()))
        .as_deref()
}

pub async fn admin_only(
    State(state): State<AppState>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    match admin_token() {
        Some(token) => {
            let given = request
                .headers()
                .get(axum::http::header::AUTHORIZATION)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.strip_prefix("Bearer "));
            if given != Some(token) {
                return error(StatusCode::UNAUTHORIZED, "this endpoint needs the gateway's admin token");
            }
        }
        None if state.config.network.contains("mainnet") => {
            return error(StatusCode::FORBIDDEN, "set ADMIN_TOKEN to use admin endpoints on mainnet");
        }
        None => {}
    }
    next.run(request).await
}

fn ai_locked() -> Option<Response> {
    admin_token().is_none().then(|| {
        error(StatusCode::FORBIDDEN, "set ADMIN_TOKEN on the gateway before connecting an AI provider; API keys are only accepted behind a token")
    })
}

pub async fn ai_settings(State(state): State<AppState>) -> Response {
    if let Some(locked) = ai_locked() {
        return locked;
    }
    Json(state.ai.describe()).into_response()
}

pub async fn ai_save(State(state): State<AppState>, Json(update): Json<common::ai::Update>) -> Response {
    if let Some(locked) = ai_locked() {
        return locked;
    }
    match state.ai.save(update).await {
        Ok(described) => Json(described).into_response(),
        Err(e) => error(StatusCode::BAD_REQUEST, &format!("{e:#}")),
    }
}

pub async fn ai_forget(State(state): State<AppState>, axum::extract::Path(provider): axum::extract::Path<String>) -> Response {
    if let Some(locked) = ai_locked() {
        return locked;
    }
    let Some(provider) = common::ai::Provider::parse(&provider) else {
        return error(StatusCode::NOT_FOUND, "unknown AI provider");
    };
    match state.ai.forget(provider) {
        Ok(described) => Json(described).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, &format!("{e:#}")),
    }
}

pub async fn spent(State(state): State<AppState>) -> Response {
    let usage = state.ledger.usage().await;
    let total: std::collections::BTreeMap<_, _> = usage.total.into_iter().collect();
    let last_minute: std::collections::BTreeMap<_, _> = usage.last_minute.into_iter().collect();
    Json(serde_json::json!({
        "asset": state.config.tree_asset,
        "total": total,
        "last_minute": last_minute,
        "ledger_error": state.ledger.error().await,
    }))
    .into_response()
}

#[derive(Debug, Deserialize)]
pub struct AuthorizeRequest {
    pub agent: String,
    pub amount: u64,
    pub service: Option<String>,
    pub asset: Option<String>,
}

pub async fn authorize(State(state): State<AppState>, Json(body): Json<AuthorizeRequest>) -> Response {
    if state.mandate.is_none() {
        return error(StatusCode::NOT_FOUND, "this gateway runs without a mandate guard (MANDATE_MODE=off)");
    }
    let cfg = &state.config;
    let asset = body.asset.as_deref().map(|given| {
        [&cfg.asset, &cfg.tree_asset]
            .into_iter()
            .find(|a| a.symbol.eq_ignore_ascii_case(given) || a.id.eq_ignore_ascii_case(given))
            .map_or_else(
                || mandate::AssetRef {
                    id: given.to_owned(),
                    symbol: given.to_uppercase(),
                },
                |a| mandate::AssetRef {
                    id: a.id.clone(),
                    symbol: a.symbol.clone(),
                },
            )
    });
    let service = body.service.map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty());
    let decision = mandate_guard::evaluate(&state, &body.agent, body.amount, service.clone(), asset.clone()).await;
    let spent = state.ledger.spent().await;
    let spent: std::collections::BTreeMap<_, _> = decision
        .path
        .iter()
        .map(|hop| (hop.name.clone(), spent.get(&hop.name).copied().unwrap_or(0)))
        .collect();
    Json(serde_json::json!({
        "approved": decision.approved(),
        "agent": body.agent,
        "amount": body.amount,
        "service": service.unwrap_or_else(|| cfg.category.clone()),
        "asset": asset.map_or_else(|| cfg.asset.symbol.clone(), |a| a.symbol),
        "reason": decision.violation.as_ref().map(ToString::to_string),
        "blocked_by": decision.violation.as_ref().map(|v| v.node.clone()),
        "violation": decision.violation.as_ref().map(|v| v.reason.kind()),
        "checks": decision.checks,
        "path": decision.path,
        "spent": spent,
        "ledger_error": state.ledger.error().await,
        "provider": cfg.provider,
    }))
    .into_response()
}

#[derive(Debug, Deserialize)]
pub struct SeedMandateRequest {
    pub name: String,
    pub budget: u64,
    #[serde(default)]
    pub allowed_services: Vec<String>,
    #[serde(default)]
    pub rate_per_minute: u64,
    #[serde(default)]
    pub max_per_call: u64,
    pub expires_in_secs: i64,
    pub parent: Option<String>,
    #[serde(default)]
    pub quarantine_allows: Vec<String>,
    #[serde(default)]
    pub quarantine_max_per_call: u64,
    #[serde(default)]
    pub allowed_assets: Vec<String>,
    #[serde(default)]
    pub signer: Option<String>,
}

pub async fn mandate_seed(
    State(state): State<AppState>,
    Json(body): Json<SeedMandateRequest>,
) -> Response {
    let Some(mock) = &state.mandate_mock else {
        return error(
            StatusCode::NOT_FOUND,
            "mandate demo endpoints require MANDATE_MODE=mock",
        );
    };
    let Some(expires_at) =
        OffsetDateTime::now_utc().checked_add(Duration::seconds(body.expires_in_secs))
    else {
        return error(StatusCode::BAD_REQUEST, "expires_in_secs out of range");
    };
    let max_per_call = if body.max_per_call == 0 {
        body.budget
    } else {
        body.max_per_call
    };

    mock.set(
        body.name.clone(),
        MandateNode {
            budget: body.budget,
            allowed_services: body.allowed_services,
            allowed_assets: body.allowed_assets,
            rate_per_minute: body.rate_per_minute,
            max_per_call,
            expires_at,
            parent: body.parent,
            quarantined: None,
            quarantine_allows: body.quarantine_allows,
            quarantine_max_per_call: body.quarantine_max_per_call,
            signer: body.signer,
        },
    );
    Json(serde_json::json!({ "seeded": body.name })).into_response()
}

#[derive(Debug, Deserialize)]
pub struct RevokeMandateRequest {
    pub name: String,
}

pub async fn mandate_revoke(
    State(state): State<AppState>,
    Json(body): Json<RevokeMandateRequest>,
) -> Response {
    let Some(mock) = &state.mandate_mock else {
        return error(
            StatusCode::NOT_FOUND,
            "mandate demo endpoints require MANDATE_MODE=mock",
        );
    };
    if !mock.revoke(&body.name) {
        return error(StatusCode::NOT_FOUND, "no such name in the demo tree");
    }
    Json(serde_json::json!({ "revoked": body.name })).into_response()
}

#[derive(Debug, Deserialize)]
pub struct QuarantineMandateRequest {
    pub name: String,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct QuarantineQuery {
    pub name: String,
}

pub async fn mandate_quarantine_read(
    State(state): State<AppState>,
    Query(query): Query<QuarantineQuery>,
) -> Response {
    let Some(mock) = &state.mandate_mock else {
        return error(
            StatusCode::NOT_FOUND,
            "mandate demo endpoints require MANDATE_MODE=mock",
        );
    };
    match mandate::MandateResolver::resolve(mock.as_ref(), &query.name).await {
        Ok(node) => Json(serde_json::json!({ "name": query.name, "quarantined": node.quarantined })).into_response(),
        Err(_) => error(StatusCode::NOT_FOUND, "no such name in the demo tree"),
    }
}

pub async fn mandate_quarantine(
    State(state): State<AppState>,
    Json(body): Json<QuarantineMandateRequest>,
) -> Response {
    let Some(mock) = &state.mandate_mock else {
        return error(
            StatusCode::NOT_FOUND,
            "mandate demo endpoints require MANDATE_MODE=mock",
        );
    };
    if !mock.quarantine(&body.name, body.reason.as_deref()) {
        return error(StatusCode::NOT_FOUND, "no such name in the demo tree");
    }
    let reason = body.reason.as_deref().and_then(mandate::quarantine_reason);
    Json(serde_json::json!({ "name": body.name, "quarantined": reason })).into_response()
}
