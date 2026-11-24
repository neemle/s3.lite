//! The fixed facts of a node and the configuration cells of the runtime hub, through their public traits.
use s3lite_ports::hubs::node::{ClusterTopology, DeploymentMode, FixedNodeFacts, NodeIdentity, TransportFacts};
use s3lite_ports::hubs::runtime::{ConfigPublisher, SettingCell};

#[test]
fn a_node_of_fixed_facts_answers_with_them_and_with_the_defaults_of_a_test() {
    let facts = FixedNodeFacts { local_node_name: "n1".to_string(), srv_port: "9000".to_string(), is_tls: true, ..Default::default() };
    assert_eq!(facts.local_node_name_hex(), "6e31");
    let _ = (facts.sys_dirs(), facts.meta_prefix());
    assert!(!facts.is_erasure_sd() && !facts.is_cicd() && facts.is_testing());
    assert!(facts.is_tls());
    assert_eq!((facts.srv_port().as_str(), facts.srv_addr().as_str()), ("9000", ":9000"));
    assert!(facts.srv_endpoint().is_empty() && facts.srv_host().is_empty());
    assert!(!facts.is_node_name_hex("6e31") && facts.proxy_endpoints().is_empty());
}

#[tokio::test]
async fn a_view_waits_for_the_next_publication_and_learns_when_its_owner_is_gone() {
    let publisher = ConfigPublisher::<u32>::default();
    let mut view = publisher.view();
    publisher.publish(5);
    assert!(view.changed().await);
    assert_eq!(*view.snapshot(), 5);
    drop(publisher);
    assert!(!view.changed().await, "the owner is gone");
}

#[test]
fn a_setting_is_read_as_a_snapshot_and_written_by_an_edit() {
    let cell = SettingCell::<u32>::default();
    assert_eq!(format!("{cell:?}"), "SettingCell(0)");
    *cell.write() = 3;
    assert_eq!(*cell.read().into_arc(), 3);
    assert_eq!(cell.update(|value| { *value += 1; *value }), 4);
}
