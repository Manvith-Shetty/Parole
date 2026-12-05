use std::collections::HashMap;

use meter::MandateHop;
use serde::Serialize;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::resolver::{MandateNode, MandateResolver};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Violation {
    Unresolvable,
    Unavailable { detail: String },
    Expired,
    OverBudget { budget: u64 },
    InsufficientAuthority { budget: u64, spent: u64 },
    OverPerCallLimit { max_per_call: u64 },
    ServiceNotPermitted { service: String },
    AssetNotPermitted { asset: String },
    Quarantined { reason: String },
    OverRate { rate_per_minute: u64, used: u64 },
    NotSigned { detail: String },
}

impl Violation {
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Unresolvable => "unresolvable",
            Self::Unavailable { .. } => "unavailable",
            Self::Expired => "expired",
            Self::OverBudget { .. } => "over_budget",
            Self::InsufficientAuthority { .. } => "insufficient_authority",
            Self::OverPerCallLimit { .. } => "over_per_call_limit",
            Self::ServiceNotPermitted { .. } => "service_not_permitted",
            Self::AssetNotPermitted { .. } => "asset_not_permitted",
            Self::Quarantined { .. } => "quarantined",
            Self::OverRate { .. } => "over_rate",
            Self::NotSigned { .. } => "not_signed",
        }
    }

    #[must_use]
    pub const fn limit(&self) -> Option<u64> {
        match self {
            Self::OverBudget { budget } | Self::InsufficientAuthority { budget, .. } => Some(*budget),
            Self::OverPerCallLimit { max_per_call } => Some(*max_per_call),
            Self::OverRate { rate_per_minute, .. } => Some(*rate_per_minute),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MandateViolation {
    pub node: String,
    pub reason: Violation,
}

impl std::fmt::Display for MandateViolation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let node = &self.node;
        match &self.reason {
            Violation::Unresolvable => write!(f, "{node} is not a registered agent"),
            Violation::Unavailable { detail } => {
                write!(f, "{node}'s mandate couldn't be read right now ({detail})")
            }
            Violation::Expired => write!(f, "{node}'s authority has expired or was revoked"),
            Violation::OverBudget { budget } => {
                write!(f, "request exceeds {node}'s authority of {budget}")
            }
            Violation::InsufficientAuthority { budget, spent } => write!(
                f,
                "request exceeds {node}'s remaining authority ({spent} of {budget} already spent)"
            ),
            Violation::OverPerCallLimit { max_per_call } => {
                write!(f, "request exceeds {node}'s per-request limit of {max_per_call}")
            }
            Violation::ServiceNotPermitted { service } => {
                write!(f, "{node}'s policy does not permit {service}")
            }
            Violation::AssetNotPermitted { asset } => {
                write!(f, "{node}'s policy does not permit paying in {asset}")
            }
            Violation::Quarantined { reason } => {
                write!(f, "{node} is quarantined ({reason})")
            }
            Violation::NotSigned { detail } => write!(f, "the request isn't signed by {node}'s key ({detail})"),
            Violation::OverRate { rate_per_minute, used } => write!(
                f,
                "request exceeds {node}'s rate of {rate_per_minute} per minute ({used} spent in the last minute)"
            ),
        }
    }
}

impl std::error::Error for MandateViolation {}

#[derive(Debug, Clone)]
pub struct SpendRequest {
    pub agent: String,
    pub amount: u64,
    pub service: Option<String>,
    pub asset: Option<AssetRef>,
}

#[derive(Debug, Clone)]
pub struct AssetRef {
    pub id: String,
    pub symbol: String,
}

pub type Spent = HashMap<String, u64>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckStatus {
    Pass,
    Fail,
    Skipped,
}

#[derive(Debug, Clone, Serialize)]
pub struct Check {
    pub id: &'static str,
    pub label: &'static str,
    pub status: CheckStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Decision {
    pub checks: Vec<Check>,
    pub path: Vec<MandateHop>,
    pub violation: Option<MandateViolation>,
}

impl Decision {
    #[must_use]
    pub const fn approved(&self) -> bool {
        self.violation.is_none()
    }
}

pub struct MandateGuard<R> {
    resolver: R,
}

impl<R: MandateResolver> MandateGuard<R> {
    pub const fn new(resolver: R) -> Self {
        Self { resolver }
    }

    pub async fn signer_of(&self, agent: &str) -> Result<Option<String>, crate::MandateError> {
        self.resolver.resolve(agent).await.map(|node| node.signer)
    }

    pub async fn check(&self, agent: &str, amount: u64) -> Result<Vec<MandateHop>, MandateViolation> {
        let request = SpendRequest {
            agent: agent.to_owned(),
            amount,
            service: None,
            asset: None,
        };
        let decision = self.evaluate(&request, &Spent::new(), None).await;
        decision.violation.map_or(Ok(decision.path), Err)
    }

    pub async fn evaluate(
        &self,
        request: &SpendRequest,
        spent: &Spent,
        tree_asset: Option<&AssetRef>,
    ) -> Decision {
        self.evaluate_with_rate(request, spent, &Spent::new(), tree_asset).await
    }

    pub async fn evaluate_with_rate(
        &self,
        request: &SpendRequest,
        spent: &Spent,
        recent: &Spent,
        tree_asset: Option<&AssetRef>,
    ) -> Decision {
        let mut guessed: Vec<String> = Vec::new();
        let mut name = request.agent.as_str();
        loop {
            guessed.push(name.to_owned());
            match name.split_once('.') {
                Some((_, rest)) if !rest.is_empty() => name = rest,
                _ => break,
            }
        }
        let mut prefetched: HashMap<String, Result<MandateNode, crate::MandateError>> = guessed
            .iter()
            .cloned()
            .zip(futures::future::join_all(guessed.iter().map(|n| self.resolver.resolve(n))).await)
            .collect();

        let mut chain: Vec<(String, MandateNode)> = Vec::new();
        let mut current = request.agent.clone();
        let broken = loop {
            let resolved = match prefetched.remove(&current) {
                Some(result) => result,
                None => self.resolver.resolve(&current).await,
            };
            match resolved {
                Ok(node) => {
                    let parent = node.parent.clone();
                    chain.push((current, node));
                    match parent {
                        Some(next) => current = next,
                        None => break None,
                    }
                }
                Err(crate::MandateError::AncestorExpired(dead)) => {
                    break Some(MandateViolation {
                        node: dead,
                        reason: Violation::Expired,
                    });
                }
                Err(crate::MandateError::Backend { node, source }) => {
                    break Some(MandateViolation {
                        node,
                        reason: Violation::Unavailable {
                            detail: format!("{source:#}"),
                        },
                    });
                }
                Err(_) => {
                    break Some(MandateViolation {
                        node: current.clone(),
                        reason: Violation::Unresolvable,
                    });
                }
            }
        };

        let path = chain
            .iter()
            .rev()
            .map(|(name, node)| MandateHop {
                name: name.clone(),
                budget: node.budget,
                expires_at: node.expires_at.format(&Rfc3339).unwrap_or_default(),
            })
            .collect();

        if let Some(violation) = broken {
            let unresolvable = matches!(violation.reason, Violation::Unresolvable | Violation::Unavailable { .. });
            let mut checks = vec![
                fail_or_pass("active", "Agent active", unresolvable.then_some(&violation)),
                skipped("quarantine", "Not quarantined"),
                skipped("authority", "Within authority"),
                skipped("per_call", "Within per-request limit"),
                skipped("rate", "Within rate limit"),
                skipped("service", "Service permitted"),
                skipped("asset", "Asset permitted"),
            ];
            checks.push(fail_or_pass(
                "expiry",
                "Authority not expired or revoked",
                (!unresolvable).then_some(&violation),
            ));
            return Decision {
                checks,
                path,
                violation: Some(violation),
            };
        }

        let now = OffsetDateTime::now_utc();
        let first = |f: &dyn Fn(&str, &MandateNode) -> Option<Violation>| {
            chain.iter().find_map(|(name, node)| {
                f(name, node).map(|reason| MandateViolation {
                    node: name.clone(),
                    reason,
                })
            })
        };

        let expiry = first(&|_, n| (n.expires_at <= now).then_some(Violation::Expired));
        let quarantine = chain.iter().rev().find_map(|(name, n)| {
            let reason = n.quarantined.as_ref()?;
            let still_allowed = request.service.as_ref().is_some_and(|service| {
                n.quarantine_allows.iter().any(|s| s.eq_ignore_ascii_case(service))
            }) && request.amount <= n.quarantine_max_per_call;
            (!still_allowed).then(|| MandateViolation {
                node: name.clone(),
                reason: Violation::Quarantined {
                    reason: reason.clone(),
                },
            })
        });
        let authority = first(&|name, n| {
            let used = spent.get(name).copied().unwrap_or(0);
            if request.amount > n.budget {
                Some(Violation::OverBudget { budget: n.budget })
            } else if used.saturating_add(request.amount) > n.budget {
                Some(Violation::InsufficientAuthority {
                    budget: n.budget,
                    spent: used,
                })
            } else {
                None
            }
        });
        let per_call = first(&|_, n| {
            (request.amount > n.max_per_call).then_some(Violation::OverPerCallLimit {
                max_per_call: n.max_per_call,
            })
        });
        let rate = first(&|name, n| {
            let used = recent.get(name).copied().unwrap_or(0);
            (n.rate_per_minute > 0 && used.saturating_add(request.amount) > n.rate_per_minute).then_some(
                Violation::OverRate {
                    rate_per_minute: n.rate_per_minute,
                    used,
                },
            )
        });
        let service = request.service.as_ref().and_then(|service| {
            first(&|_, n| {
                (!n.allowed_services.iter().any(|s| s.eq_ignore_ascii_case(service)))
                    .then(|| Violation::ServiceNotPermitted {
                        service: service.clone(),
                    })
            })
        });
        let asset = request.asset.as_ref().and_then(|asset| {
            first(&|_, n| {
                let permitted = if n.allowed_assets.is_empty() {
                    tree_asset.is_none_or(|tree| same_asset(tree, asset))
                } else {
                    n.allowed_assets.iter().any(|a| {
                        a.eq_ignore_ascii_case(&asset.id) || a.eq_ignore_ascii_case(&asset.symbol)
                    })
                };
                (!permitted).then(|| Violation::AssetNotPermitted {
                    asset: asset.symbol.clone(),
                })
            })
        });

        let checks = vec![
            fail_or_pass("active", "Agent active", None),
            fail_or_pass("quarantine", "Not quarantined", quarantine.as_ref()),
            fail_or_pass("authority", "Within authority", authority.as_ref()),
            fail_or_pass("per_call", "Within per-request limit", per_call.as_ref()),
            fail_or_pass("rate", "Within rate limit", rate.as_ref()),
            if request.service.is_some() {
                fail_or_pass("service", "Service permitted", service.as_ref())
            } else {
                skipped("service", "Service permitted")
            },
            if request.asset.is_some() {
                fail_or_pass("asset", "Asset permitted", asset.as_ref())
            } else {
                skipped("asset", "Asset permitted")
            },
            fail_or_pass("expiry", "Authority not expired or revoked", expiry.as_ref()),
        ];

        let violation = expiry
            .or(quarantine)
            .or(service)
            .or(asset)
            .or(authority)
            .or(per_call)
            .or(rate);
        Decision {
            checks,
            path,
            violation,
        }
    }
}

fn same_asset(a: &AssetRef, b: &AssetRef) -> bool {
    a.id.eq_ignore_ascii_case(&b.id)
}

fn fail_or_pass(id: &'static str, label: &'static str, violation: Option<&MandateViolation>) -> Check {
    Check {
        id,
        label,
        status: if violation.is_some() {
            CheckStatus::Fail
        } else {
            CheckStatus::Pass
        },
        node: violation.map(|v| v.node.clone()),
        detail: violation.map(ToString::to_string),
    }
}

const fn skipped(id: &'static str, label: &'static str) -> Check {
    Check {
        id,
        label,
        status: CheckStatus::Skipped,
        node: None,
        detail: None,
    }
}

#[cfg(test)]
mod tests {
    use time::Duration;

    use super::*;
    use crate::MockResolver;

    fn node(budget: u64, parent: Option<&str>) -> MandateNode {
        MandateNode {
            budget,
            allowed_services: vec!["inference".into()],
            allowed_assets: Vec::new(),
            rate_per_minute: budget,
            max_per_call: budget,
            expires_at: OffsetDateTime::now_utc() + Duration::days(1),
            parent: parent.map(str::to_owned),
            quarantined: None,
            quarantine_allows: Vec::new(),
            quarantine_max_per_call: 0,
            signer: None,
        }
    }

    fn three_level_tree() -> MockResolver {
        let resolver = MockResolver::new();
        resolver.set("root.eth", node(1_000, None));
        resolver.set("mid.root.eth", node(500, Some("root.eth")));
        resolver.set("leaf.mid.root.eth", node(100, Some("mid.root.eth")));
        resolver
    }

    #[tokio::test]
    async fn a_healthy_chain_authorizes_the_leaf() {
        let guard = MandateGuard::new(three_level_tree());
        let path = guard.check("leaf.mid.root.eth", 50).await.unwrap();
        assert_eq!(
            path.iter().map(|h| h.name.as_str()).collect::<Vec<_>>(),
            vec!["root.eth", "mid.root.eth", "leaf.mid.root.eth"],
            "path is returned root first"
        );
    }

    #[tokio::test]
    async fn a_mid_chain_expiry_blocks_the_leaf_even_though_the_leaf_is_fine() {
        let resolver = three_level_tree();
        resolver.revoke("mid.root.eth");
        let guard = MandateGuard::new(resolver);

        let err = guard.check("leaf.mid.root.eth", 50).await.unwrap_err();
        assert_eq!(err.node, "mid.root.eth");
        assert_eq!(err.reason, Violation::Expired);
    }

    #[tokio::test]
    async fn revoking_the_root_blocks_every_descendant_live() {
        let resolver = three_level_tree();
        let guard = MandateGuard::new(resolver);

        assert!(guard.check("leaf.mid.root.eth", 50).await.is_ok());

        guard.resolver.revoke("root.eth");
        let err = guard.check("leaf.mid.root.eth", 50).await.unwrap_err();
        assert_eq!(err.node, "root.eth");
        assert_eq!(err.reason, Violation::Expired);
    }

    #[tokio::test]
    async fn an_amount_over_an_ancestors_budget_is_rejected() {
        let guard = MandateGuard::new(three_level_tree());
        let err = guard.check("leaf.mid.root.eth", 150).await.unwrap_err();
        assert_eq!(err.node, "leaf.mid.root.eth");
        assert_eq!(err.reason, Violation::OverBudget { budget: 100 });
    }

    fn request(amount: u64, service: &str) -> SpendRequest {
        SpendRequest {
            agent: "leaf.mid.root.eth".into(),
            amount,
            service: Some(service.into()),
            asset: Some(usdc()),
        }
    }

    fn usdc() -> AssetRef {
        AssetRef {
            id: "0.0.429274".into(),
            symbol: "USDC".into(),
        }
    }

    #[tokio::test]
    async fn an_allowed_request_passes_every_check() {
        let guard = MandateGuard::new(three_level_tree());
        let decision = guard.evaluate(&request(50, "inference"), &Spent::new(), Some(&usdc())).await;
        assert!(decision.approved());
        assert!(decision.checks.iter().all(|c| c.status == CheckStatus::Pass));
    }

    #[tokio::test]
    async fn a_service_outside_the_policy_is_the_reason_even_when_also_too_dear() {
        let guard = MandateGuard::new(three_level_tree());
        let decision = guard.evaluate(&request(150, "compute"), &Spent::new(), Some(&usdc())).await;
        let violation = decision.violation.unwrap();
        assert_eq!(violation.reason, Violation::ServiceNotPermitted { service: "compute".into() });
        let failed: Vec<_> = decision
            .checks
            .iter()
            .filter(|c| c.status == CheckStatus::Fail)
            .map(|c| c.id)
            .collect();
        assert_eq!(failed, vec!["authority", "per_call", "rate", "service"]);
    }

    #[tokio::test]
    async fn spending_so_far_counts_against_every_ancestor() {
        let guard = MandateGuard::new(three_level_tree());
        let spent = Spent::from([("leaf.mid.root.eth".to_owned(), 80)]);
        let decision = guard.evaluate(&request(30, "inference"), &spent, Some(&usdc())).await;
        let violation = decision.violation.unwrap();
        assert_eq!(violation.node, "leaf.mid.root.eth");
        assert_eq!(violation.reason, Violation::InsufficientAuthority { budget: 100, spent: 80 });

        let spent = Spent::from([("mid.root.eth".to_owned(), 480)]);
        let decision = guard.evaluate(&request(30, "inference"), &spent, Some(&usdc())).await;
        assert_eq!(decision.violation.unwrap().node, "mid.root.eth");
    }

    #[tokio::test]
    async fn only_the_tree_asset_is_permitted_without_an_allowed_assets_record() {
        let guard = MandateGuard::new(three_level_tree());
        let mut req = request(50, "inference");
        req.asset = Some(AssetRef {
            id: "hbar".into(),
            symbol: "HBAR".into(),
        });
        let decision = guard.evaluate(&req, &Spent::new(), Some(&usdc())).await;
        assert_eq!(decision.violation.unwrap().reason, Violation::AssetNotPermitted { asset: "HBAR".into() });
    }

    #[tokio::test]
    async fn a_revoked_ancestor_skips_what_cannot_be_judged() {
        let resolver = three_level_tree();
        resolver.revoke("root.eth");
        let guard = MandateGuard::new(resolver);
        let decision = guard.evaluate(&request(50, "inference"), &Spent::new(), Some(&usdc())).await;
        let expiry = decision.checks.iter().find(|c| c.id == "expiry").unwrap();
        assert_eq!(expiry.status, CheckStatus::Fail);
        assert_eq!(expiry.node.as_deref(), Some("root.eth"));
    }

    #[tokio::test]
    async fn a_quarantined_leaf_cannot_spend_and_the_reason_is_kept() {
        let resolver = three_level_tree();
        resolver.quarantine("leaf.mid.root.eth", Some("news:0x5f3e"));
        let guard = MandateGuard::new(resolver);

        let decision = guard.evaluate(&request(50, "inference"), &Spent::new(), Some(&usdc())).await;
        let violation = decision.violation.unwrap();
        assert_eq!(violation.node, "leaf.mid.root.eth");
        assert_eq!(violation.reason, Violation::Quarantined { reason: "news:0x5f3e".into() });
        assert_eq!(violation.reason.kind(), "quarantined");
        let line = decision.checks.iter().find(|c| c.id == "quarantine").unwrap();
        assert_eq!(line.status, CheckStatus::Fail);
    }

    #[tokio::test]
    async fn a_quarantined_ancestor_blocks_every_child_and_is_named_first() {
        let resolver = three_level_tree();
        resolver.quarantine("leaf.mid.root.eth", Some("logs"));
        resolver.quarantine("root.eth", Some("owner freeze"));
        let guard = MandateGuard::new(resolver);

        let err = guard.check("leaf.mid.root.eth", 10).await.unwrap_err();
        assert_eq!(err.node, "root.eth");
        assert_eq!(err.to_string(), "root.eth is quarantined (owner freeze)");
    }

    #[tokio::test]
    async fn clearing_the_record_lets_the_agent_spend_again() {
        let resolver = three_level_tree();
        resolver.quarantine("leaf.mid.root.eth", Some("logs"));
        let guard = MandateGuard::new(resolver);
        assert!(guard.check("leaf.mid.root.eth", 10).await.is_err());

        guard.resolver.quarantine("leaf.mid.root.eth", Some("0"));
        assert!(guard.check("leaf.mid.root.eth", 10).await.is_ok());
    }

    #[tokio::test]
    async fn quarantine_shrinks_the_mandate_instead_of_freezing_it() {
        let resolver = three_level_tree();
        resolver.set(
            "leaf.mid.root.eth",
            MandateNode {
                quarantine_allows: vec!["inference".into()],
                quarantine_max_per_call: 20,
                ..node(100, Some("mid.root.eth"))
            },
        );
        resolver.quarantine("leaf.mid.root.eth", Some("logs:api#9f2c"));
        let guard = MandateGuard::new(resolver);

        let small = guard.evaluate(&request(10, "inference"), &Spent::new(), Some(&usdc())).await;
        assert!(small.approved(), "{:?}", small.violation);

        let big = guard.evaluate(&request(50, "inference"), &Spent::new(), Some(&usdc())).await;
        assert_eq!(big.violation.unwrap().reason, Violation::Quarantined { reason: "logs:api#9f2c".into() });

        let ops = guard.evaluate(&request(1, "ops"), &Spent::new(), Some(&usdc())).await;
        assert_eq!(ops.violation.unwrap().reason.kind(), "quarantined");
    }

    #[tokio::test]
    async fn expiry_outranks_quarantine() {
        let resolver = three_level_tree();
        resolver.quarantine("leaf.mid.root.eth", Some("logs"));
        resolver.revoke("leaf.mid.root.eth");
        let guard = MandateGuard::new(resolver);
        let err = guard.check("leaf.mid.root.eth", 10).await.unwrap_err();
        assert_eq!(err.reason, Violation::Expired);
    }

    #[tokio::test]
    async fn the_rate_limit_counts_the_last_minute_at_every_hop() {
        let resolver = three_level_tree();
        resolver.set(
            "mid.root.eth",
            MandateNode {
                rate_per_minute: 60,
                ..node(500, Some("root.eth"))
            },
        );
        let guard = MandateGuard::new(resolver);
        let recent = Spent::from([("mid.root.eth".to_owned(), 50)]);
        let ok = guard.evaluate_with_rate(&request(10, "inference"), &Spent::new(), &recent, Some(&usdc())).await;
        assert!(ok.approved());
        let over = guard.evaluate_with_rate(&request(11, "inference"), &Spent::new(), &recent, Some(&usdc())).await;
        let v = over.violation.unwrap();
        assert_eq!(v.node, "mid.root.eth");
        assert_eq!(v.reason, Violation::OverRate { rate_per_minute: 60, used: 50 });
    }

    #[tokio::test]
    async fn a_zero_rate_means_no_rate_limit() {
        let resolver = three_level_tree();
        resolver.set("leaf.mid.root.eth", MandateNode { rate_per_minute: 0, ..node(100, Some("mid.root.eth")) });
        let guard = MandateGuard::new(resolver);
        let recent = Spent::from([("leaf.mid.root.eth".to_owned(), 1_000_000)]);
        let d = guard.evaluate_with_rate(&request(10, "inference"), &Spent::new(), &recent, Some(&usdc())).await;
        assert!(d.approved(), "{:?}", d.violation);
    }

    struct Failing;

    impl MandateResolver for Failing {
        async fn resolve(&self, ens_name: &str) -> Result<MandateNode, crate::MandateError> {
            Err(crate::MandateError::Backend {
                node: ens_name.to_owned(),
                source: anyhow::anyhow!("rpc timed out"),
            })
        }
    }

    #[tokio::test]
    async fn an_rpc_failure_is_unavailable_not_unregistered() {
        let guard = MandateGuard::new(Failing);
        let err = guard.check("leaf.root.eth", 1).await.unwrap_err();
        assert_eq!(err.reason.kind(), "unavailable");
        assert!(err.to_string().contains("rpc timed out"));
    }

    #[test]
    fn quarantine_records_parse() {
        assert_eq!(crate::resolver::quarantine_reason(""), None);
        assert_eq!(crate::resolver::quarantine_reason(" 0 "), None);
        assert_eq!(crate::resolver::quarantine_reason("web:abc"), Some("web:abc".into()));
    }

    #[tokio::test]
    async fn an_unregistered_agent_is_unresolvable() {
        let guard = MandateGuard::new(MockResolver::new());
        let err = guard.check("nobody.eth", 1).await.unwrap_err();
        assert_eq!(err.node, "nobody.eth");
        assert_eq!(err.reason, Violation::Unresolvable);
    }
}
