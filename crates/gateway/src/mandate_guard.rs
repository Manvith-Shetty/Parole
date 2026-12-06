use axum::extract::{Query, Request, State};
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use mandate::{
    AssetRef, Decision, MandateError, MandateNode, MandateResolver, MandateViolation, MockResolver, SpendRequest,
};
use meter::Refusal;

use crate::hcs::{HcsMessage, now_rfc3339};
use crate::routes::{AppState, InferQuery, error};

pub enum AnyResolver {
    Mock(std::sync::Arc<MockResolver>),
    Ens(mandate::SepoliaResolver),
}

impl MandateResolver for AnyResolver {
    async fn resolve(&self, ens_name: &str) -> Result<MandateNode, MandateError> {
        match self {
            Self::Mock(resolver) => resolver.resolve(ens_name).await,
            Self::Ens(resolver) => resolver.resolve(ens_name).await,
        }
    }
}

pub async fn gate(
    State(state): State<AppState>,
    Query(query): Query<InferQuery>,
    request: Request,
    next: Next,
) -> Response {
    if state.mandate.is_none() {
        return next.run(request).await;
    }

    let Some(agent) = query.agent else {
        return error(StatusCode::BAD_REQUEST, "missing ?agent=<ens-subname>");
    };
    let Some(quote_id) = query.quote else {
        return error(StatusCode::BAD_REQUEST, "missing ?quote=<id>");
    };
    let Some(amount) = state.quotes.price_of(&quote_id) else {
        return error(StatusCode::BAD_REQUEST, "unknown or spent quote id");
    };

    if let Some(violation) = signature_violation(&state, &agent, &quote_id, request.headers()).await {
        tracing::warn!(%agent, reason = %violation, "agent signature check failed");
        record_refusal(&state, &agent, &quote_id, amount, &violation);
        let body = serde_json::json!({
            "error": violation.to_string(),
            "blocked_by": violation.node,
            "violation": violation.reason.kind(),
        });
        return (StatusCode::FORBIDDEN, axum::Json(body)).into_response();
    }

    let decision = evaluate(&state, &agent, amount, None, None).await;
    match &decision.violation {
        None => {
            let names: Vec<String> = decision.path.iter().map(|hop| hop.name.clone()).collect();
            state.quotes.record_mandate_path(&quote_id, decision.path);
            state.ledger.reserve(&quote_id, names, amount);
            let response = next.run(request).await;
            let status = response.status();
            if !status.is_success() && status != StatusCode::PAYMENT_REQUIRED {
                state.ledger.release(&quote_id);
            }
            response
        }
        Some(violation) => {
            tracing::warn!(%agent, node = %violation.node, reason = ?violation.reason, "mandate check failed");
            record_refusal(&state, &agent, &quote_id, amount, violation);
            let body = serde_json::json!({
                "error": violation.to_string(),
                "blocked_by": violation.node,
                "violation": violation.reason.kind(),
                "checks": decision.checks,
            });
            (StatusCode::FORBIDDEN, axum::Json(body)).into_response()
        }
    }
}

fn signer_required(state: &AppState) -> bool {
    std::env::var("PAROLE_REQUIRE_SIGNER").is_ok_and(|v| v == "1" || v == "true")
        || state.config.network.contains("mainnet")
}

async fn signature_violation(
    state: &AppState,
    agent: &str,
    quote_id: &str,
    headers: &axum::http::HeaderMap,
) -> Option<MandateViolation> {
    let guard = state.mandate.as_ref()?;
    let not_signed = |detail: &str| MandateViolation {
        node: agent.to_owned(),
        reason: mandate::Violation::NotSigned { detail: detail.to_owned() },
    };
    let expected = match guard.signer_of(agent).await {
        Ok(Some(expected)) => expected,
        Ok(None) if signer_required(state) => return Some(not_signed("the name has no signer record")),
        Ok(None) | Err(_) => return None,
    };
    let Ok(expected) = expected.parse::<mandate::Address>() else {
        return Some(not_signed("the signer record isn't an address"));
    };
    let Some(signature) = headers.get(mandate::SIGNATURE_HEADER).and_then(|v| v.to_str().ok()) else {
        return Some(not_signed("no signature sent"));
    };
    match mandate::recover_agent(quote_id, agent, signature) {
        Some(found) if found == expected => None,
        Some(_) => Some(not_signed("signed by a different key")),
        None => Some(not_signed("the signature doesn't parse")),
    }
}

pub async fn evaluate(
    state: &AppState,
    agent: &str,
    amount: u64,
    service: Option<String>,
    asset: Option<AssetRef>,
) -> Decision {
    let cfg = &state.config;
    let guard = state.mandate.as_ref().expect("evaluate needs a mandate guard");
    let usage = state.ledger.usage().await;
    let request = SpendRequest {
        agent: agent.to_owned(),
        amount,
        service: Some(service.unwrap_or_else(|| cfg.category.clone())),
        asset: Some(asset.unwrap_or_else(|| AssetRef {
            id: cfg.asset.id.clone(),
            symbol: cfg.asset.symbol.clone(),
        })),
    };
    let tree = AssetRef {
        id: cfg.tree_asset.id.clone(),
        symbol: cfg.tree_asset.symbol.clone(),
    };
    guard
        .evaluate_with_rate(&request, &usage.total, &usage.last_minute, Some(&tree))
        .await
}

fn record_refusal(
    state: &AppState,
    agent: &str,
    quote_id: &str,
    amount: u64,
    violation: &MandateViolation,
) {
    let (kind, limit) = (violation.reason.kind(), violation.reason.limit());
    let cfg = &state.config;
    let refusal = Refusal {
        kind: "parole.mandate.refusal.v1".into(),
        provider: cfg.provider.clone(),
        quote_id: quote_id.to_owned(),
        agent: agent.to_owned(),
        amount,
        asset: cfg.asset.id.clone(),
        network: cfg.network.clone(),
        blocked_by: violation.node.clone(),
        violation: kind.into(),
        limit,
        reason: violation.to_string(),
        refused_at: now_rfc3339(),
        service: Some(cfg.category.clone()),
    };
    if let Some(tx) = &state.hcs
        && let Err(error) = tx.send(HcsMessage::Refusal(refusal.clone()))
    {
        tracing::warn!(%error, "refusal channel closed");
    }
    state.receipts.push_refusal(refusal);
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use axum::Router;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use axum::routing::post;
    use mandate::MandateGuard;
    use meter::{AssetInfo, PriceModel};
    use r402_hedera::chain::HederaChainReference;
    use time::{Duration, OffsetDateTime};
    use tower::ServiceExt;

    use super::*;
    use crate::env::Config;
    use crate::hcs::ReceiptLog;
    use crate::quotes::QuoteStore;

    fn healthy_node() -> MandateNode {
        MandateNode {
            budget: 1_000,
            allowed_services: vec!["inference".into()],
            allowed_assets: Vec::new(),
            rate_per_minute: 1_000,
            max_per_call: 1_000,
            expires_at: OffsetDateTime::now_utc() + Duration::days(1),
            parent: None,
            quarantined: None,
            quarantine_allows: Vec::new(),
            quarantine_max_per_call: 0,
            signer: None,
        }
    }

    fn test_state(mock: MockResolver) -> AppState {
        let mock = Arc::new(mock);
        let guard = Arc::new(MandateGuard::new(AnyResolver::Mock(Arc::clone(&mock))));

        let cfg = Config {
            provider: "test-provider".into(),
            model: "test-model".into(),
            port: 0,
            base_url: "http://localhost:0".parse().unwrap(),
            network: "hedera:testnet".into(),
            chain: HederaChainReference::Testnet,
            pay_to: "0.0.1001".into(),
            pay_to_address: "0.0.1001".parse().unwrap(),
            asset: AssetInfo {
                id: "0.0.0".into(),
                symbol: "HBAR".into(),
                decimals: 8,
            },
            pricing: PriceModel {
                per_1k_input: 1,
                per_1k_output: 1,
                minimum: 1,
            },
            facilitator_url: "http://localhost:0".into(),
            quote_ttl_secs: 60,
            hcs: None,
            upstream: None,
            category: "inference".into(),
            description: String::new(),
            tree_asset: AssetInfo {
                id: "0.0.0".into(),
                symbol: "HBAR".into(),
                decimals: 8,
            },
            mirror_url: "http://localhost:0".into(),
        };

        AppState {
            config: Arc::new(cfg),
            quotes: Arc::new(QuoteStore::new(60)),
            receipts: Arc::new(ReceiptLog::default()),
            hcs: None,
            mandate: Some(guard),
            mandate_mock: Some(mock),
            ledger: Arc::new(crate::ledger::SpendLedger::new("http://localhost:0", None, "0.0.0")),
            broker: None,
            ops: None,
            ai: common::ai::AiStore::open(std::env::temp_dir().join("parole-gateway-test-ai-none.json"), None).unwrap(),
            wallet: Arc::new(
                common::hedera_wallet::GeneratedWallet::new(&[5u8; 32], "testnet", Some("http://localhost:0".into()), None)
                    .unwrap(),
            ),
        }
    }

    fn app(state: AppState) -> Router {
        Router::new()
            .route(
                "/v1/infer",
                post(|| async { StatusCode::OK })
                    .layer(axum::middleware::from_fn_with_state(state.clone(), gate)),
            )
            .with_state(state)
    }

    async fn infer(state: &AppState, quote: &str, agent: &str) -> Response {
        app(state.clone())
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!("/v1/infer?quote={quote}&agent={agent}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap()
    }

    async fn infer_signed(state: &AppState, quote: &str, agent: &str, signature: Option<&str>) -> Response {
        let mut builder = Request::builder().method("POST").uri(format!("/v1/infer?quote={quote}&agent={agent}"));
        if let Some(signature) = signature {
            builder = builder.header(mandate::SIGNATURE_HEADER, signature);
        }
        app(state.clone()).oneshot(builder.body(Body::empty()).unwrap()).await.unwrap()
    }

    #[tokio::test]
    async fn a_name_with_a_signer_needs_that_keys_signature() {
        let key = mandate::AgentKey::parse("0x59c6995e998f97a5a0044966f0945389dc9e86dae88c7a8412f4603b6b78690d").unwrap();
        let mock = MockResolver::new();
        mock.set("root.eth", MandateNode { signer: Some(format!("{:#x}", key.address())), ..healthy_node() });
        let state = test_state(mock);
        state.quotes.insert("q1".into(), "hi".into(), 16, 100);

        let unsigned = infer_signed(&state, "q1", "root.eth", None).await;
        assert_eq!(unsigned.status(), StatusCode::FORBIDDEN);
        assert_eq!(state.receipts.refusals()[0].violation, "not_signed");

        let other = mandate::AgentKey::parse("0x5de4111afa1a4b94908f83103eb1f1706367c2e68ca870fc3fb9a804cdab365a").unwrap();
        let wrong = infer_signed(&state, "q1", "root.eth", Some(&other.sign("q1", "root.eth").unwrap())).await;
        assert_eq!(wrong.status(), StatusCode::FORBIDDEN);

        let wrong_quote = infer_signed(&state, "q1", "root.eth", Some(&key.sign("q2", "root.eth").unwrap())).await;
        assert_eq!(wrong_quote.status(), StatusCode::FORBIDDEN);

        let signed = infer_signed(&state, "q1", "root.eth", Some(&key.sign("q1", "root.eth").unwrap())).await;
        assert_eq!(signed.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn a_healthy_mandate_reaches_the_handler_and_records_its_path() {
        let mock = MockResolver::new();
        mock.set("root.eth", healthy_node());
        let state = test_state(mock);
        state.quotes.insert("q1".into(), "hi".into(), 16, 100);

        let response = infer(&state, "q1", "root.eth").await;

        assert_eq!(response.status(), StatusCode::OK);
        let path = state.quotes.get("q1").unwrap().mandate_path.unwrap();
        let names: Vec<&str> = path.iter().map(|hop| hop.name.as_str()).collect();
        assert_eq!(names, vec!["root.eth"], "mandate path root-first");
    }

    #[tokio::test]
    async fn a_dead_mandate_is_blocked_before_the_handler_ever_runs() {
        let mock = MockResolver::new();
        mock.set("root.eth", healthy_node());
        mock.revoke("root.eth");
        let state = test_state(mock);
        state.quotes.insert("q1".into(), "hi".into(), 16, 100);

        let response = infer(&state, "q1", "root.eth").await;

        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert!(state.quotes.get("q1").unwrap().mandate_path.is_none());

        let refusals = state.receipts.refusals();
        assert_eq!(refusals.len(), 1, "a block is recorded, not just logged");
        assert_eq!(refusals[0].agent, "root.eth");
        assert_eq!(refusals[0].blocked_by, "root.eth");
        assert_eq!(refusals[0].violation, "expired");
        assert_eq!(refusals[0].amount, 100);
        assert_eq!(refusals[0].limit, None);
    }

    #[tokio::test]
    async fn a_refusal_names_the_ancestor_and_the_ceiling_it_breached() {
        let mock = MockResolver::new();
        mock.set("root.eth", healthy_node());
        mock.set(
            "leaf.root.eth",
            MandateNode {
                max_per_call: 50,
                parent: Some("root.eth".into()),
                ..healthy_node()
            },
        );
        let state = test_state(mock);
        state.quotes.insert("q1".into(), "hi".into(), 16, 100);

        let response = infer(&state, "q1", "leaf.root.eth").await;

        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        let refusal = &state.receipts.refusals()[0];
        assert_eq!(refusal.agent, "leaf.root.eth");
        assert_eq!(refusal.blocked_by, "leaf.root.eth");
        assert_eq!(refusal.violation, "over_per_call_limit");
        assert_eq!(refusal.limit, Some(50));
    }

    #[tokio::test]
    async fn a_malformed_request_is_not_recorded_as_a_refusal() {
        let state = test_state(MockResolver::new());

        let response = infer(&state, "no-such-quote", "root.eth").await;

        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert!(state.receipts.refusals().is_empty());
    }

    #[tokio::test]
    async fn an_unknown_agent_is_blocked() {
        let state = test_state(MockResolver::new());
        state.quotes.insert("q1".into(), "hi".into(), 16, 100);

        let response = infer(&state, "q1", "nobody.eth").await;

        assert_eq!(response.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn an_unknown_quote_is_rejected_before_the_mandate_is_even_resolved() {
        let mock = MockResolver::new();
        mock.set("root.eth", healthy_node());
        let state = test_state(mock);

        let response = infer(&state, "no-such-quote", "root.eth").await;

        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }
}
