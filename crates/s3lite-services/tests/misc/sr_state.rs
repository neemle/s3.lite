//! The state of site replication as the actions on the peers use it: the clients of the peers, the answers of the actions
//! gathered into one error, the peers that cannot be reached and the failures that are logged.
use futures::future::BoxFuture;
use s3lite_ctx::Ctx;
use s3lite_services::admin_types::PeerInfo;
use s3lite_services::cmd::*;
use s3lite_testkit::services_server::{ROOT_ACCESS_KEY, TestServer};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

fn peer(name: &str, endpoint: &str) -> PeerInfo {
    PeerInfo { name: name.into(), endpoint: endpoint.into(), ..Default::default() }
}

fn state_of(peers: &[(&str, PeerInfo)]) -> SrState {
    SrState { name: "site-a".into(), peers: peers.iter().map(|(id, info)| (id.to_string(), info.clone())).collect(), service_account_access_key: SITE_REPLICATOR_SVC_ACC.into(), ..Default::default() }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_client_of_a_peer_needs_the_service_account_of_the_site_and_a_peer_the_site_knows() {
    let server = TestServer::start("sr-state-clients").await;
    let deps = SrDeps::of(server.app);
    let state = state_of(&[("peer-1", peer("one", "http://127.0.0.1:9"))]);

    assert!(state.get_peer_creds(deps.iam).is_err(), "the service account does not exist yet");
    assert!(state.get_site_client(deps, "peer-1").is_err());

    let options = NewServiceAccountOpts { access_key: SITE_REPLICATOR_SVC_ACC.to_string(), secret_key: "replicator-secret".to_string(), allow_site_replicator_account: true, ..Default::default() };
    server.app.iam.iam_sys.new_service_account(&Ctx::background(), ROOT_ACCESS_KEY, Vec::new(), options).await.expect("the service account");
    assert_eq!(state.get_peer_creds(deps.iam).unwrap().secret_key, "replicator-secret");
    assert!(state.get_site_client(deps, "peer-1").is_ok());
    assert!(state.get_site_client(deps, "peer-2").is_err(), "a peer the site does not know");
    assert!(state.get_site_client_with_endpoint(deps, "peer-1", "http://127.0.0.1:10").is_ok());
    assert!(state.get_site_client_with_endpoint(deps, "peer-2", "http://127.0.0.1:10").is_err());
}

#[test]
fn the_answers_of_the_peers_are_one_error_unless_every_peer_succeeded() {
    let state = state_of(&[("peer-1", peer("one", "http://127.0.0.1:9")), ("peer-2", peer("two", "http://127.0.0.1:9"))]);
    assert!(state.to_error_from_err_map(&HashMap::new(), "edit").is_ok());
    assert!(state.to_error_from_err_map(&HashMap::from([("peer-1".to_string(), Ok(())), ("peer-2".to_string(), Ok(()))]), "edit").is_ok());
    let error = state.to_error_from_err_map(&HashMap::from([("peer-1".to_string(), Ok(())), ("peer-2".to_string(), Err(anyhow::anyhow!("no answer"))), ("peer-3".to_string(), Ok(()))]), "edit").unwrap_err().to_string();
    assert!(error.contains("'edit' on site one (peer-1): succeeded") && error.contains("two (peer-2): failed(no answer)"), "{error}");
    assert!(error.contains("on site  (peer-3): succeeded"), "a peer that is not known has no name");
    assert!(state.annotate_err("saving", Ok(())).is_ok() && state.annotate_peer_err("peer", "saving", Ok(())).is_ok());
    assert_eq!(state.annotate_err("saving", Err(anyhow::anyhow!("no space"))).unwrap_err().to_string(), "site-a: saving: no space");
    assert_eq!(state.annotate_peer_err("two", "saving", Err(anyhow::anyhow!("no space"))).unwrap_err().to_string(), "site-a->two: saving: no space");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_action_runs_on_this_site_and_on_every_peer_and_a_peer_that_cannot_be_reached_is_marked_offline() {
    let server = TestServer::start("sr-state-actions").await;
    let replication: &ReplState = &server.app.repl;
    // the site that is no member of a site replication has no deployment ID: the peer of that ID is this site
    let this = replication.site_replication_sys.deployment_id();
    let state = state_of(&[(this.as_str(), peer("this", "http://127.0.0.1:9")), ("peer-down", peer("down", "http://127.0.0.1:9")), ("peer-odd", peer("odd", "not a url")), ("peer-fine", peer("fine", "http://127.0.0.1:19"))]);
    let ran = Arc::new(AtomicUsize::new(0));
    let peer_action = |counter: Arc<AtomicUsize>| -> PeerActionFn<'static> {
        Box::new(move |id: String, _info: PeerInfo| -> BoxFuture<'static, anyhow::Result<()>> {
            let counter = counter.clone();
            Box::pin(async move {
                counter.fetch_add(1, Ordering::SeqCst);
                match id.as_str() {
                    "peer-down" | "peer-odd" => Err(std::io::Error::from(std::io::ErrorKind::ConnectionRefused).into()),
                    _ => Ok(()),
                }
            })
        })
    };
    let self_ran = ran.clone();
    let self_action: SelfActionFn<'static> = Box::new(move || -> BoxFuture<'static, anyhow::Result<()>> {
        let counter = self_ran.clone();
        Box::pin(async move {
            counter.fetch_add(100, Ordering::SeqCst);
            Ok(())
        })
    });

    let error = state.conc_do(replication, Some(self_action), peer_action(ran.clone()), "edit").await.unwrap_err().to_string();
    assert!(error.contains("down (peer-down): failed") && error.contains("fine (peer-fine): succeeded"), "{error}");
    assert_eq!(ran.load(Ordering::SeqCst), 103, "this site and three peers");
    // the health of an endpoint is first watched when it is first asked about: the next failures mark it offline
    let down = url::Url::parse("http://127.0.0.1:9").unwrap();
    for _ in 0..50 {
        if replication.bucket_target_sys.is_offline(&down) {
            break;
        }
        // (a site without an action of its own has nothing to do)
        assert!(state.conc_do(replication, None, peer_action(ran.clone()), "edit").await.is_err());
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(replication.bucket_target_sys.is_offline(&down), "the peer that refused is offline");
    assert!(!replication.bucket_target_sys.is_offline(&url::Url::parse("http://127.0.0.1:19").unwrap()));
    // asked again, the peer that is offline already stays so
    assert!(state.conc_do(replication, None, peer_action(ran.clone()), "edit").await.is_err());
    state.log_peer_failure("down", "saving", anyhow::anyhow!("no space"));
}
