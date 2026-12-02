use super::*;
use crate::{AppState, ConfigError, NoPeers, ObjectLayer, SrState, admin_types};
use s3lite_service_core::cmd::SrDeps;
use s3lite_time::Timestamp;
use s3lite_types::cmd::StorageError;
use std::{
    collections::HashMap,
    sync::{Arc, atomic::Ordering},
};

mod config_objects;
pub(super) use config_objects::ConfigObjects;

fn configured_site() -> (SiteReplicationSys, Arc<ConfigObjects>) {
    let app = Box::leak(Box::new(AppState::new()));
    let objects = Arc::new(ConfigObjects::new());
    app.infra.objects.svc_set(Some(objects.clone()));
    app.notify.notification_sys.svc_set(Some(Arc::new(NoPeers)));
    app.cells.rt.deployment_id_ptr.store(Some(Arc::new("local".into())));
    let site = SiteReplicationSys::default();
    site.set_deps(SrDeps::of(app));
    (site, objects)
}

fn peer_state() -> SrState {
    let peer = |id: &str, name: &str, endpoint: &str| admin_types::PeerInfo {
        deployment_id: id.into(),
        name: name.into(),
        endpoint: endpoint.into(),
        ..Default::default()
    };
    SrState {
        name: "London".into(),
        peers: HashMap::from([
            ("local".into(), peer("local", "London", "https://london.example")),
            ("west".into(), peer("west", "Dublin", "https://dublin.example")),
        ]),
        service_account_access_key: crate::SITE_REPLICATOR_SVC_ACC.into(),
        updated_at: Timestamp::from_secs_nanos(1_700_000_000, 0),
    }
}

#[tokio::test]
async fn saved_site_state_is_restored_after_restart_and_removed_when_unlinked() {
    let (site, objects) = configured_site();
    let expected = peer_state();
    site.save_to_disk(expected.clone()).await.unwrap();
    assert!(site.is_enabled());
    let path = get_sr_state_file_path();
    let content = objects.files.lock().unwrap()[&path].clone();
    let persisted: SrStateData = serde_json::from_slice(&content).unwrap();
    assert_eq!(persisted.version, SR_STATE_FORMAT_VERSION1);
    assert_eq!(persisted.sr_state.peers, expected.peers);

    let restarted = SiteReplicationSys::default();
    restarted.set_deps(site.deps());
    let layer: Arc<dyn ObjectLayer> = objects.clone();
    assert!(restarted.load_state_until_ready(&layer).await);
    let (loaded, enabled) = restarted.state_snapshot();
    assert!(enabled);
    assert_eq!(loaded.updated_at, expected.updated_at);
    assert_eq!(loaded.service_account_access_key, expected.service_account_access_key);
    let (peer, local) = restarted.get_peer_for_upload("west").await;
    assert!(!local);
    assert_eq!(peer.endpoint_url.unwrap().host_str(), Some("dublin.example"));

    restarted.remove_from_disk().await.unwrap();
    assert!(!objects.files.lock().unwrap().contains_key(&path));
    assert!(restarted.state_snapshot().0.peers.is_empty());
    assert!(!restarted.is_enabled());
    assert!(!site.load_state_until_ready(&layer).await);
    assert!(!site.is_enabled());
    assert!(site.state_snapshot().0.peers.is_empty());
}

#[tokio::test]
async fn an_unreadable_or_incompatible_config_leaves_the_active_site_state_intact() {
    let (site, objects) = configured_site();
    let expected = peer_state();
    site.save_to_disk(expected.clone()).await.unwrap();
    let layer: Arc<dyn ObjectLayer> = objects.clone();
    objects.fail_read.store(true, Ordering::SeqCst);
    let error = site.load_from_disk(&layer).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk));
    objects.fail_read.store(false, Ordering::SeqCst);

    let replacement = SrStateData {
        version: SR_STATE_FORMAT_VERSION1 + 1,
        sr_state: SrState::default(),
    };
    let path = get_sr_state_file_path();
    objects
        .files
        .lock()
        .unwrap()
        .insert(path.clone(), serde_json::to_vec(&replacement).unwrap());
    let error = site.load_from_disk(&layer).await.unwrap_err();
    assert!(error.to_string().contains("Unexpected ClusterRepl state version"));
    assert!(site.is_enabled());
    assert_eq!(site.state_snapshot().0.peers, expected.peers);

    objects.files.lock().unwrap().remove(&path);
    let error = site.load_from_disk(&layer).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &ConfigError::NotFound));
    assert!(!site.is_enabled());
}

#[tokio::test]
async fn an_empty_persisted_topology_disables_site_replication_after_reload() {
    let (site, objects) = configured_site();
    site.save_to_disk(peer_state()).await.unwrap();
    site.save_to_disk(SrState::default()).await.unwrap();
    let layer: Arc<dyn ObjectLayer> = objects.clone();
    assert!(site.load_state_until_ready(&layer).await);
    assert!(!site.is_enabled());
    assert!(site.state_snapshot().0.peers.is_empty());
}

#[tokio::test]
async fn newer_expiry_state_updates_the_flag_and_preserves_the_configured_endpoint() {
    let (site, objects) = configured_site();
    let initial = peer_state();
    site.save_to_disk(initial.clone()).await.unwrap();
    let mut from_peer = initial.peers.clone();
    from_peer.get_mut("west").unwrap().replicate_ilm_expiry = true;
    from_peer.get_mut("west").unwrap().endpoint = "https://former-dublin.example".into();
    from_peer.insert("retired".into(), admin_types::PeerInfo {
        deployment_id: "retired".into(),
        endpoint: "https://retired.example".into(),
        replicate_ilm_expiry: true,
        ..Default::default()
    });
    let updated_at = initial.updated_at + chrono::Duration::seconds(1);
    let request = admin_types::SRStateEditReq {
        peers: from_peer,
        updated_at,
    };
    site.peer_state_edit_req(request).await.unwrap();

    let old = admin_types::SRStateEditReq {
        peers: initial.peers,
        updated_at: initial.updated_at,
    };
    site.peer_state_edit_req(old).await.unwrap();
    let state = site.clone_state();
    assert!(state.peers["west"].replicate_ilm_expiry);
    assert_eq!(state.peers["west"].endpoint, "https://dublin.example");
    assert!(!state.peers.contains_key("retired"));
    assert_eq!(state.updated_at, updated_at);
    let bytes = objects.files.lock().unwrap()[&get_sr_state_file_path()].clone();
    let saved: SrStateData = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(saved.sr_state.peers, state.peers);
}
