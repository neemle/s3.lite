//! What the start-up check makes of what the peers answer: a peer with another disk format ends it, whoever else matches.
use super::*;
use crate::cmd::bootstrap_peer_server::server_system_config::DISK_SETTINGS;

fn report(prefix: &str) -> ServerSystemConfig {
    let mut report = ServerSystemConfig { checksum: "abc".to_string(), ..Default::default() };
    for name in DISK_SETTINGS {
        report.srv_env.insert(name.to_string(), if name.ends_with("PREFIX") { prefix.to_string() } else { "same".to_string() });
    }
    report
}

fn verification() -> PeerVerification<'static> {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let ctx: &'static Ctx = Box::leak(Box::new(Ctx::background()));
    PeerVerification {
        app,
        ctx,
        config: report("a"),
        clients: Vec::new(),
        findings: parking_lot::Mutex::new(VerificationFindings { online_servers: 0, offline_endpoints: Vec::new(), incorrect_configs: Vec::new() }),
        refusal: parking_lot::Mutex::new(None),
    }
}

#[test]
fn a_split_cluster_is_refused_although_each_node_finds_a_peer_that_matches() {
    // four nodes, two with one prefix and two with the other: each node has a peer of its own kind and two of the other
    let node = verification();
    node.note("n2:9000", node.config.diff(&report("a")));
    node.note("n3:9000", node.config.diff(&report("b")));
    node.note("n4:9000", node.config.diff(&report("b")));

    assert_eq!(node.findings.lock().online_servers, 1, "the matching peer counts, which is what used to let the node go on");
    assert!(node.findings.lock().incorrect_configs.is_empty(), "a disk setting is no configuration to wait out");
    let refusal = node.refusal.lock().take().expect("a refusal").to_string();
    assert!(refusal.contains("n3:9000") && !refusal.contains("n4:9000"), "the first peer that differs is named: {refusal}");
    assert!(refusal.contains("S3LITE_INTERNAL_META_PREFIX"), "{refusal}");
}

#[test]
fn a_peer_that_does_not_report_the_disk_settings_is_refused_too() {
    let node = verification();
    let mut older = report("a");
    older.srv_env.clear();
    node.note("old:9000", node.config.diff(&older));
    assert!(node.refusal.lock().is_some());
}

#[test]
fn other_differences_are_waited_out_and_do_not_end_the_check() {
    let node = verification();
    let mut other = report("a");
    other.checksum = "other binary".to_string();
    node.note("n2:9000", node.config.diff(&other));
    assert!(node.refusal.lock().is_none());
    assert_eq!(node.findings.lock().incorrect_configs.len(), 1);
    assert_eq!(node.findings.lock().online_servers, 0);
}
