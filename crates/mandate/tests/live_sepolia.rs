use mandate::{MandateGuard, MandateResolver, http};
use url::Url;

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name} to run the live test"))
}

#[tokio::test]
#[ignore]
async fn guard_matches_the_live_tree_state() {
    let rpc: Url = env("PAROLE_RPC_URL").parse().expect("bad PAROLE_RPC_URL");
    let registry: mandate::Address = env("PAROLE_TOP_REGISTRY").parse().expect("bad registry");
    let leaf = env("PAROLE_LEAF");
    let expect_dark = std::env::var("PAROLE_EXPECT_DARK").is_ok();

    let resolver = http(rpc, registry);
    if !expect_dark {
        let node = resolver
            .resolve(&leaf)
            .await
            .expect("leaf must resolve on Sepolia");
        assert!(node.budget > 0, "leaf budget must be seeded");
    }

    let guard = MandateGuard::new(resolver);
    match guard.check(&leaf, 1).await {
        Ok(hops) => {
            assert!(
                !expect_dark,
                "tree is dark but the guard authorized — attribution broken"
            );
            let names: Vec<_> = hops.iter().map(|h| h.name.as_str()).collect();
            assert_eq!(
                names,
                ["root", "agent.root", &leaf][..],
                "chain must walk root first, leaf last"
            );
            println!("live chain ok: {names:?}");
        }
        Err(e) => {
            assert!(
                expect_dark,
                "healthy tree must authorize, got violation: {e}"
            );
            assert_eq!(e.node, "root", "dark tree must blame the root");
            assert_eq!(
                e.reason,
                mandate::Violation::Expired,
                "dead root must report Expired"
            );
            println!("dark tree ok: blocked by root ({e})");
        }
    }
}

#[tokio::test]
#[ignore]
async fn watcher_quarantines_and_clears_the_live_leaf() {
    let rpc: Url = env("PAROLE_RPC_URL").parse().expect("bad PAROLE_RPC_URL");
    let registry: mandate::Address = env("PAROLE_TOP_REGISTRY").parse().expect("bad registry");
    let leaf = env("PAROLE_LEAF");
    let keys = mandate::KeyFile::load_or_create(std::path::Path::new(&env("PAROLE_KEY_FILE"))).expect("key file");
    let watcher = mandate::EnsQuarantiner::with_signer(rpc.clone(), registry, keys.signer(mandate::keys::WATCHER));

    watcher.set(&leaf, Some("news:live-test")).await.expect("quarantine write");
    assert_eq!(watcher.get(&leaf).await.unwrap(), "news:live-test");
    let node = http(rpc.clone(), registry).resolve(&leaf).await.unwrap();
    assert_eq!(node.quarantined.as_deref(), Some("news:live-test"));

    watcher.set(&leaf, None).await.expect("quarantine clear");
    assert!(mandate::quarantine_reason(&watcher.get(&leaf).await.unwrap()).is_none());
    let node = http(rpc, registry).resolve(&leaf).await.unwrap();
    assert!(node.quarantined.is_none());
}

#[tokio::test]
#[ignore]
async fn signer_records_match_the_key_file() {
    let rpc: Url = env("PAROLE_RPC_URL").parse().expect("bad PAROLE_RPC_URL");
    let registry: mandate::Address = env("PAROLE_TOP_REGISTRY").parse().expect("bad registry");
    let keys = mandate::KeyFile::load_or_create(std::path::Path::new(&env("PAROLE_KEY_FILE"))).expect("key file");
    for name in ["root", "agent.root", "sub.agent.root"] {
        let node = http(rpc.clone(), registry).resolve(name).await.unwrap();
        let recorded: mandate::Address = node.signer.as_deref().expect("no signer record").parse().unwrap();
        assert_eq!(recorded, keys.agent_key(name).address(), "{name}");
        let signature = keys.agent_key(name).sign("q-live", name).unwrap();
        assert_eq!(mandate::recover_agent("q-live", name, &signature), Some(recorded), "{name}");
    }
}
