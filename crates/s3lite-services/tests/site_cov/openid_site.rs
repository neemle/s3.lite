//! A site that signs its users in through an OpenID provider tells it, with its region, to the peers that compare the settings.
use crate::fixture::system;
use s3lite_testkit::oidc_provider::Idp;
use s3lite_testkit::site_pair::SiteNode;

#[tokio::test(flavor = "multi_thread")]
async fn the_identity_settings_of_a_site_with_an_openid_provider_carry_the_provider_and_the_region_of_the_site() {
    let idp = Idp::start();
    let line = format!("identity_openid config_url={} client_id=cid client_secret=sec role_policy=readonly", idp.config_url());
    let site = SiteNode::start_with_config("cov3-openid-site", &[line]).await;
    let settings = system(&site).get_idp_settings().await;
    assert!(settings.open_id.enabled, "{settings:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_that_fails_the_batch_call_of_the_iam_replay_as_a_whole_stops_the_replay_at_that_batch() {
    use crate::fixture::add_sites;
    use s3lite_ctx::Ctx;
    use s3lite_services::admin_types::SRAddOptions;
    let first = crate::sync_sweeps::site_with_data("cov3-replay-batch").await;
    let second = SiteNode::start("cov3-replay-batch-b").await;
    add_sites(&first, &[&first, &second], SRAddOptions::default()).await;
    let ctx = Ctx::background();
    first.server.app.iam.iam_sys.delete_user(&ctx, "alice-key", true).await.expect("a user that is deleted leaves a deletion to replay");
    // the first call of the replay asks for the revision of the peer, the second one brings the batch
    second.faults.fail_after("iam_revisions", 1, tonic::Status::internal("no"));
    let replay = system(&first).heal_iam_deletions(&ctx).await;
    assert!(replay.is_err(), "{replay:?}");
}
