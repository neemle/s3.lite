use super::*;

#[test]
fn a_process_without_a_remote_target_transport_uses_the_default_for_readiness() {
    let replication = ReplState::new();

    let transport = readiness_transport(&replication);

    assert!(Arc::ptr_eq(&transport, &*xhttp::DEFAULT_TRANSPORT));
}
