use s3lite_iam_store::{AppState, AuthCtx, AuthPorts};

#[test]
fn auth_ports_borrow_the_slots_of_the_current_application() {
    let state = AppState::new();
    let auth = AuthCtx::of(&state);
    assert!(std::ptr::eq(AuthPorts::active_cred(&auth), &auth.iam.active_cred));
    assert!(std::ptr::eq(AuthPorts::iam_sys(&auth), &auth.iam.iam_sys));
    assert!(std::ptr::eq(AuthPorts::notification_sys(&auth), &auth.notify.notification_sys));
    assert!(std::ptr::eq(AuthPorts::site_replication_sys(&auth), &auth.repl.site_replication_sys));
    assert!(std::ptr::eq(AuthPorts::site_replicator_cred(&auth), &auth.repl.site_replicator_cred));
    assert!(std::ptr::eq(AuthPorts::policy_sys(&auth), &auth.buckets.policy_sys));
}

#[test]
fn auth_ports_report_a_local_node_without_configured_external_providers() {
    let state = AppState::new();
    let auth = AuthCtx::of(&state);
    assert!(AuthPorts::authz_plugin(&auth).is_none());
    assert!(AuthPorts::authn_plugin(&auth).is_none());
    assert!(AuthPorts::kms(&auth).is_none());
    assert_eq!(AuthPorts::local_node_name(&auth), auth.host.node.local_node_name());
    assert!(!AuthPorts::is_dist_erasure(&auth));
}
