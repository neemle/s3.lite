use super::notify_transport;
use crate::cmd::AppState;
use std::sync::Arc;

#[test]
fn the_notification_targets_are_given_the_trust_roots_of_the_node() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    assert!(notify_transport(app.host_ports()).tls.root_c_as.is_none());

    *app.cells.rt.root_c_as.write() = Some(Arc::new(Vec::new()));
    let transport = notify_transport(app.host_ports());

    assert!(transport.client.is_some() && transport.tls.root_c_as.is_some());
}
