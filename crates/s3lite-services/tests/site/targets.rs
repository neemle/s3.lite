//! Editing the endpoints of the sites: what happens to the replication targets of the buckets, and the clients of the sites.
use crate::fixture::{Linked, STATUS_SUCCESS, add_sites, linked, make_bucket, system};
use crate::heal_support::heal_until;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::MakeBucketOptions;
use s3lite_services::admin_types::{self, BucketBandwidth, PeerInfo, SREditOptions, SRAddOptions, SRIAMItem, SRIAMUser};
use s3lite_services::cmd::{SiteClient, SrDeps};
use s3lite_testkit::site_pair::SiteNode;

fn moved(site: &SiteNode) -> String {
    site.endpoint().replace("127.0.0.1", "localhost")
}

fn host_of(endpoint: &str) -> String {
    endpoint.trim_start_matches("http://").to_string()
}

async fn targets_of(site: &SiteNode) -> Vec<admin_types::BucketTarget> {
    site.server.app.repl.bucket_target_sys.list_bucket_targets(&Ctx::background(), "photos").unwrap().targets
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_endpoint_with_a_sync_mode_and_a_bandwidth_limit_reaches_the_targets_of_the_buckets() {
    let Linked { first, second, .. } = linked("targets-edit").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    let peer = PeerInfo {
        name: "site-b".to_string(),
        deployment_id: second.server.app.cells.rt.deployment_id(),
        endpoint: moved(&second),
        sync_state: admin_types::SYNC_ENABLED,
        default_bandwidth: BucketBandwidth { limit: 1 << 20, is_set: true, ..Default::default() },
        ..Default::default()
    };
    let status = system(&first).edit_peer_cluster(&first.server.app.repl, peer, SREditOptions::default()).await.unwrap();
    assert!(status.success, "{status:?}");
    let targets = targets_of(&first).await;
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].endpoint, host_of(&moved(&second)));
    assert_eq!((targets[0].bandwidth_limit, targets[0].replication_sync), (1 << 20, true));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_that_changed_its_own_endpoint_gets_the_targets_of_the_others_repaired_by_the_healing() {
    let Linked { first, second, .. } = linked("targets-heal").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    let own = PeerInfo { name: "site-a".to_string(), deployment_id: first.server.app.cells.rt.deployment_id(), endpoint: moved(&first), ..Default::default() };
    let status = system(&first).edit_peer_cluster(&first.server.app.repl, own, SREditOptions::default()).await.unwrap();
    assert!(status.success, "{status:?}");
    let expected = host_of(&moved(&first));
    assert!(targets_of(&second).await.iter().all(|target| target.endpoint != expected), "the other site still has the old endpoint");
    heal_until(&second, "the target of the other site", || async { targets_of(&second).await.iter().any(|target| target.endpoint == expected) }).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_that_joins_a_setup_with_expiry_replication_gets_it_too() {
    let Linked { first, second, .. } = linked("targets-ilm").await;
    let on = SREditOptions { enable_ilm_expiry_replication: true, ..Default::default() };
    assert!(system(&first).edit_peer_cluster(&first.server.app.repl, PeerInfo::default(), on).await.unwrap().success);
    let third = SiteNode::start("targets-ilm-c").await;
    let status = add_sites(&first, &[&first, &second, &third], SRAddOptions { replicate_ilm_expiry: false }).await;
    assert_eq!(status.status, STATUS_SUCCESS);
    for site in [&first, &second, &third] {
        assert!(system(site).get_cluster_info().await.unwrap().sites.iter().all(|peer| peer.replicate_ilm_expiry));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_of_a_secure_peer_is_made_without_calling_it() {
    let site = SiteNode::start("targets-https").await;
    let client = SiteClient::dial(SrDeps::of(site.server.app), "https", "127.0.0.1:9", "site-replicator-0", "secret-secret").unwrap();
    assert_eq!(client.endpoint(), "https://127.0.0.1:9");
    assert!(client.info().await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_deletion_of_a_user_that_still_exists_is_not_replicated() {
    let Linked { first, second, .. } = linked("targets-undeleted").await;
    let ctx = Ctx::background();
    let request = admin_types::AddOrUpdateUserReq { secret_key: "alice-secret-key".to_string(), status: "enabled".to_string().into(), ..Default::default() };
    for site in [&first, &second] {
        site.server.app.iam.iam_sys.create_user(&ctx, "alice-key", request.clone()).await.unwrap();
    }
    let user = SRIAMUser { access_key: "alice-key".to_string(), is_delete_req: true, user_req: None };
    let item = SRIAMItem { type_: admin_types::SRIAM_ITEM_IAM_USER.to_string(), iam_user: Some(user), updated_at: s3lite_time::Timestamp::now(), ..Default::default() };
    system(&first).iam_change_hook(item).await.unwrap();
    assert!(second.server.app.iam.iam_sys.get_user_info(&ctx, "alice-key").await.is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failing_peer_is_named_when_the_iam_of_the_new_site_cannot_be_synced() {
    let first = SiteNode::start("targets-sync-iam").await;
    let second = SiteNode::start("targets-sync-iam-b").await;
    first.server.app.iam.iam_sys.set_policy(&Ctx::background(), "reader", s3lite_services::cmd::parse_policy_strict_bytes(br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::*"]}]}"#).unwrap()).await.unwrap();
    second.faults.fail("iam_revisions", tonic::Status::internal("no"));
    let status = add_sites(&first, &[&first, &second], SRAddOptions::default()).await;
    assert!(status.success && !status.initial_sync_error_message.is_empty(), "{status:?}");
}
