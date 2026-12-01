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

#[test]
fn fixed_node_facts_supply_custom_volumes_and_local_defaults() {
    let standard = FixedNodeFacts::default();
    assert_eq!(standard.sys_dirs(), SysDirs::standard());
    let volumes = SysDirs::new(".volume.sys").unwrap();
    let facts = FixedNodeFacts {
        is_erasure: true,
        is_tls: true,
        srv_port: "9443".into(),
        domain_names: vec!["objects.example".into()],
        sys_dirs: Some(volumes.clone()),
        ..Default::default()
    };
    assert_eq!(facts.sys_dirs(), volumes);
    assert_eq!(facts.meta_prefix(), MetaPrefix::default());
    assert!(facts.is_erasure() && facts.is_tls());
    assert!(!facts.is_erasure_sd() && !facts.is_cicd());
    assert_eq!(facts.srv_port(), "9443");
    assert_eq!((facts.srv_host().as_str(), facts.srv_endpoint().as_str()), ("", ""));
    assert_eq!(facts.domain_names(), ["objects.example"]);
    assert!(!facts.is_node_name_hex("6e31"));
}
