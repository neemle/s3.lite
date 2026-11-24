use super::*;

#[test]
fn fixed_facts_answer_through_the_narrow_ports_and_the_aggregate() {
    let facts = FixedNodeFacts { local_node_name: "n1:9000".into(), deployment_id: "dep".into(), is_dist_erasure: true, srv_port: "9000".into(), ..Default::default() };
    let all: &dyn NodeFacts = &facts;
    let identity: &dyn NodeIdentity = all;
    let mode: &dyn DeploymentMode = all;
    let transport: &dyn TransportFacts = all;
    assert_eq!(identity.local_node_name(), "n1:9000");
    assert_eq!(identity.local_node_name_hex(), "6e313a39303030");
    assert_eq!(identity.deployment_id(), "dep");
    assert!(mode.is_dist_erasure() && !mode.is_erasure() && mode.is_testing());
    assert_eq!(transport.srv_addr(), ":9000");
    assert!(all.endpoints().0.is_empty() && all.domain_names().is_empty() && all.proxy_endpoints().is_empty());
}
