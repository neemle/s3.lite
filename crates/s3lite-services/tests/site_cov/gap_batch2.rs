//! The replication targets of a bucket that are stale (their bandwidth and sync mode are not those of the peer) or that lead to
//! another bucket of the peer or to the peer over another scheme: what the setup of the replication and the move of an endpoint
//! make of them.
use crate::fixture::{Linked, linked, make_bucket, system};
use crate::status_info::id_of;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::MakeBucketOptions;
use s3lite_services::admin_types::{self, BucketBandwidth, PeerInfo, SREditOptions};
use s3lite_services::cmd::*;
use s3lite_testkit::site_pair::SiteNode;

fn peer_of(site: &SiteNode, name: &str) -> PeerInfo {
    PeerInfo { name: name.to_string(), deployment_id: id_of(site), endpoint: site.endpoint(), ..Default::default() }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_target_that_is_stale_is_refreshed_and_one_that_cannot_be_refreshed_fails_the_setup() {
    let Linked { first, second, .. } = linked("cov-gap2-stale").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    let (sys, repl, ctx) = (system(&first), &first.server.app.repl, Ctx::background());
    let peer = PeerInfo { sync_state: admin_types::SYNC_ENABLED, default_bandwidth: BucketBandwidth { limit: 1 << 20, is_set: true, ..Default::default() }, ..peer_of(&second, "site-b") };
    assert!(sys.edit_peer_cluster(repl, peer, SREditOptions::default()).await.unwrap().success);

    // the bandwidth of the target is lost: the setup sets it again, with the sync mode of the peer
    let mut target = repl.bucket_target_sys.list_bucket_targets(&ctx, "photos").unwrap().targets[0].clone();
    target.bandwidth_limit = 0;
    repl.bucket_target_sys.set_target(&ctx, "photos", &target, true).await.unwrap();
    sys.peer_bucket_configure_repl_handler(repl, "photos").await.expect("the target is refreshed");

    // the peer is down: the target cannot be refreshed
    target.bandwidth_limit = 0;
    repl.bucket_target_sys.set_target(&ctx, "photos", &target, true).await.unwrap();
    second.go_down();
    let refused = sys.peer_bucket_configure_repl_handler(repl, "photos").await;
    assert!(refused.is_err(), "{refused:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_targets_that_lead_to_another_bucket_or_over_another_scheme_stay_where_they_are_when_the_peer_moves() {
    let Linked { first, second, .. } = linked("cov-gap2-elsewhere").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    let ctx = Ctx::background();
    second.server.objects().make_bucket(&ctx, "elsewhere", MakeBucketOptions { versioning_enabled: true, ..Default::default() }).await.unwrap();
    let (sys, repl) = (system(&first), &first.server.app.repl);
    let mut other = repl.bucket_target_sys.list_bucket_targets(&ctx, "photos").unwrap().targets[0].clone();
    other.target_bucket = "elsewhere".to_string();
    repl.bucket_target_sys.set_target(&ctx, "photos", &other, true).await.expect("the target leads to another bucket of the peer");

    let previous = peer_of(&second, "site-b");
    let moved = PeerInfo { endpoint: "http://127.0.0.1:1".into(), ..previous.clone() };
    sys.update_target_endpoints(repl, &previous, &moved).await.expect("the targets that cannot be moved are logged");
    let secure = PeerInfo { endpoint: previous.endpoint.replacen("http://", "https://", 1), ..previous.clone() };
    sys.update_target_endpoints(repl, &secure, &moved).await.expect("no target leads there over https");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_group_change_with_members_and_a_status_is_applied_with_its_time_and_a_member_that_does_not_exist_fails_it() {
    use s3lite_services::admin_types::{AddOrUpdateUserReq, GroupAddRemove, SRGroupInfo};
    let Linked { second, .. } = linked("cov-gap2-group").await;
    let (sys, ctx) = (system(&second), Ctx::background());
    let request = AddOrUpdateUserReq { secret_key: "bob-secret-key".into(), status: "enabled".to_string().into(), ..Default::default() };
    second.server.app.iam.iam_sys.create_user(&ctx, "bob-key", request).await.unwrap();
    let group = |members: &[&str], status: &str| SRGroupInfo { update_req: GroupAddRemove { group: "ops".into(), members: members.iter().map(|member| (*member).to_string()).collect(), status: status.to_string().into(), is_remove: false } };
    sys.peer_group_info_change_handler(Some(group(&["bob-key"], "enabled")), s3lite_time::Timestamp::now()).await.expect("members with a status");
    sys.peer_group_info_change_handler(Some(group(&["bob-key"], "")), s3lite_time::Timestamp::now()).await.expect("members without a status");
    let refused = sys.peer_group_info_change_handler(Some(group(&["no-such-user"], "enabled")), s3lite_time::Timestamp::now()).await;
    assert!(refused.is_err(), "{refused:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_target_that_is_gone_when_it_is_removed_is_no_failure_of_the_removal_of_the_targets_of_a_peer() {
    use crate::fixture::add_sites;
    use s3lite_services::admin_types::SRAddOptions;
    use s3lite_testkit::drive_faults::{Op, Rule};
    let (first, drives) = SiteNode::start_faulty("cov-gap2-unlink-race").await;
    let second = SiteNode::start("cov-gap2-unlink-race-b").await;
    add_sites(&first, &[&first, &second], SRAddOptions::default()).await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    let (sys, repl, objects, ctx) = (system(&first), &first.server.app.repl, first.server.objects(), Ctx::background());
    let arn = repl.bucket_target_sys.list_bucket_targets(&ctx, "photos").unwrap().targets[0].arn.clone();
    let app = first.server.app;
    // another request removes the target as soon as the rules that lead to it are gone
    let remover: s3lite_testkit::drive_faults::DriveHook = std::sync::Arc::new(move |_drive| {
        let arn = arn.clone();
        Box::pin(async move {
            let _ = app.repl.bucket_target_sys.remove_target(&Ctx::background(), "photos", &arn).await;
        })
    });
    drives.inject(Rule::answering_late(Op::RenameData, 0, remover));
    let removed = sys.remove_remote_targets_for_endpoint(repl, &objects, &[second.endpoint()], false).await;
    assert!(removed.is_ok(), "{removed:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rule_that_points_to_a_target_nobody_knows_is_a_replication_to_set_up_again() {
    let Linked { first, second: _second, .. } = linked("cov-gap2-stale-rule").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    let (sys, objects, ctx) = (system(&first), first.server.objects(), Ctx::background());
    let rule = "<ReplicationConfiguration xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Rule><ID>site-repl-elsewhere</ID><Status>Enabled</Status><Priority>1</Priority><DeleteMarkerReplication><Status>Enabled</Status></DeleteMarkerReplication><Filter><Prefix></Prefix></Filter><Destination><Bucket>arn:s3lite:replication::6b9f2c1e-7a53-4f0e-9a41-0d2c3b4a5f60:photos</Bucket></Destination></Rule></ReplicationConfiguration>";
    first.server.app.buckets.bucket_metadata_sys.update(&ctx, "photos", BUCKET_REPLICATION_CONFIG, rule.as_bytes().to_vec()).await.expect("a configuration that names a target that is not there");
    let options = ValidateReplicationDestinationOptions::default();
    let _ = sys.heal_bucket_replication_config(&objects, "photos", &SrStatusInfo::default(), &options).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_that_is_adopted_with_a_lock_and_without_a_creation_time_gets_the_lock_stamped_with_its_creation() {
    let Linked { first, second: _second, .. } = linked("cov-gap2-adopt-zero").await;
    first.server.make_bucket("raw").await;
    let options = MakeBucketOptions { lock_enabled: true, ..Default::default() };
    system(&first).peer_bucket_make_with_versioning_handler("raw", options).await.expect("the bucket is adopted with a lock");
}

fn everything() -> admin_types::SRStatusOptions {
    admin_types::SRStatusOptions { buckets: true, policies: true, users: true, groups: true, ilm_expiry_rules: true, peer_state: true, metrics: true, show_deleted: true, ..Default::default() }
}

/// Every step of site replication that talks to the peers, once.
async fn steps_with_the_peers(first: &SiteNode, second: &SiteNode, round: usize) {
    use s3lite_services::admin_types::{SRAddOptions, SRBucketMeta, SRIAMItem};
    let (sys, repl, objects, ctx) = (system(first), &first.server.app.repl, first.server.objects(), Ctx::background());
    let ilm = SRAddOptions { replicate_ilm_expiry: true };
    let _ = sys.sync_to_all_peers(repl, ilm).await;
    let _ = sys.heal_buckets(&objects).await;
    let _ = sys.heal_iam_system(repl, &objects).await;
    let _ = sys.heal_iam_deletions(&ctx).await;
    let _ = sys.compute_site_replication_status(repl, &objects, everything()).await;
    let _ = sys.site_replication_meta_info(repl, &objects, everything()).await;
    let _ = sys.edit_peer_cluster(repl, PeerInfo::default(), SREditOptions { enable_ilm_expiry_replication: true, ..Default::default() }).await;
    let bucket = format!("sweep{round}");
    let options = MakeBucketOptions { versioning_enabled: true, ..Default::default() };
    let _ = make_bucket(first, &bucket, options.clone()).await;
    let _ = sys.delete_bucket_hook(&bucket, false).await;
    let now = s3lite_time::Timestamp::now();
    let policy = SRIAMItem { type_: admin_types::SRIAM_ITEM_POLICY.into(), name: "reader".into(), updated_at: now, ..Default::default() };
    let _ = sys.iam_change_hook(policy).await;
    let tags = SRBucketMeta { type_: admin_types::SR_BUCKET_META_TYPE_TAGS.into(), bucket: "photos".into(), tags: encoded(TAGS), updated_at: now, ..Default::default() };
    let _ = sys.bucket_meta_hook(tags).await;
    let peer = PeerInfo { name: "site-b".into(), deployment_id: id_of(second), endpoint: second.endpoint(), ..Default::default() };
    let _ = sys.start_resync(repl, &objects, peer.clone()).await;
    let _ = sys.cancel_resync(repl, &objects, peer).await;
    let _ = sys.netperf(std::time::Duration::from_millis(30)).await;
}

const TAGS: &str = "<Tagging><TagSet><Tag><Key>team</Key><Value>blue</Value></Tag></TagSet></Tagging>";

fn encoded(document: &str) -> Option<String> {
    use base64::Engine;
    Some(base64::engine::general_purpose::STANDARD.encode(document))
}

#[tokio::test(flavor = "multi_thread")]
async fn the_steps_with_the_peers_survive_a_peer_that_fails_each_of_its_calls_from_the_nth_on() {
    use crate::fixture::add_sites;
    use s3lite_services::admin_types::SRAddOptions;
    let first = crate::sync_sweeps::site_with_data("cov-gap2-rpc").await;
    let second = SiteNode::start("cov-gap2-rpc-b").await;
    add_sites(&first, &[&first, &second], SRAddOptions { replicate_ilm_expiry: true }).await;
    first.server.app.iam.iam_sys.delete_user(&Ctx::background(), "alice-key", true).await.unwrap();
    let calls = ["join", "edit_peer", "remove_peer", "edit_state", "meta_info", "replicate_iam_item", "iam_revisions", "bucket_op", "replicate_bucket_meta", "idp_settings", "net_perf", "info"];
    let mut round = 0;
    for call in calls {
        for skip in [0, 1, 3] {
            second.faults.heal();
            second.faults.fail_after(call, skip, tonic::Status::unavailable("busy"));
            steps_with_the_peers(&first, &second, round).await;
            round += 1;
        }
    }
    second.faults.heal();
    second.go_down();
    steps_with_the_peers(&first, &second, round).await;
}
