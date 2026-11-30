use super::*;

#[test]
fn an_expiry_edit_cannot_restore_a_removed_deployment() {
    let origin = admin_types::PeerInfo {
        deployment_id: "local".into(),
        endpoint: "https://local.example".into(),
        ..Default::default()
    };
    let known = admin_types::PeerInfo {
        deployment_id: "west".into(),
        endpoint: "https://west.example".into(),
        ..Default::default()
    };
    let removed = admin_types::PeerInfo {
        deployment_id: "retired".into(),
        endpoint: "https://retired.example".into(),
        replicate_ilm_expiry: true,
        ..Default::default()
    };
    let mut local = HashMap::from([
        (origin.deployment_id.clone(), origin.clone()),
        (known.deployment_id.clone(), known.clone()),
    ]);
    let update = admin_types::PeerInfo {
        endpoint: "https://former-west.example".into(),
        replicate_ilm_expiry: true,
        ..known.clone()
    };
    let incoming = HashMap::from([
        (update.deployment_id.clone(), update),
        (removed.deployment_id.clone(), removed),
    ]);

    apply_peer_expiry_settings(&mut local, &incoming);

    let expected = admin_types::PeerInfo { replicate_ilm_expiry: true, ..known };
    assert_eq!(local["local"], origin);
    assert_eq!(local["west"], expected);
    assert!(!local.contains_key("retired"));
}
