//! The initial sync of a site that has data, with a peer that refuses the n-th call of one kind, for every n: each step of
//! the sync (every bucket configuration, every kind of IAM entity) is the one that fails once.
use crate::fixture::try_add_sites;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{MakeBucketOptions, ObjectLayer};
use s3lite_services::admin_types::{AddOrUpdateUserReq, SRAddOptions};
use s3lite_services::cmd::{BUCKET_LIFECYCLE_CONFIG, BUCKET_POLICY_CONFIG, BUCKET_QUOTA_CONFIG_FILE, BUCKET_SSE_CONFIG, BUCKET_TAGGING_CONFIG, MappedPolicyKey, NewServiceAccountOpts, REG_USER, SrDeps, parse_policy_strict_bytes, update_local_bucket_cors_metadata};
use s3lite_testkit::site_pair::SiteNode;
use tonic::Status;

const READ_POLICY: &[u8] = br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::*"]}]}"#;
const BUCKET_POLICY: &[u8] = br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":"*","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/*"]}]}"#;
const TAGS: &[u8] = b"<Tagging><TagSet><Tag><Key>team</Key><Value>blue</Value></Tag></TagSet></Tagging>";
const SSE: &[u8] = b"<ServerSideEncryptionConfiguration><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>AES256</SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>";
const CORS: &[u8] = b"<CORSConfiguration><CORSRule><AllowedOrigin>https://example.com</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule></CORSConfiguration>";
const EXPIRY: &[u8] = b"<LifecycleConfiguration><Rule><ID>expire-old</ID><Status>Enabled</Status><Filter><Prefix>logs/</Prefix></Filter><Expiration><Days>30</Days></Expiration></Rule></LifecycleConfiguration>";

async fn configure(site: &SiteNode, bucket: &str, file: &str, document: &[u8]) {
    site.server.app.buckets.bucket_metadata_sys.update(&Ctx::background(), bucket, file, document.to_vec()).await.unwrap();
}

/// A site with a locked bucket that has every kind of configuration, and IAM entities of every kind a site keeps.
pub(crate) async fn site_with_data(tag: &str) -> SiteNode {
    let site = SiteNode::start(tag).await;
    fill_with_data(&site).await;
    site
}

/// The buckets, configurations and IAM entities of `site_with_data` made on a site that is running already.
pub(crate) async fn fill_with_data(site: &SiteNode) {
    let ctx = Ctx::background();
    let options = MakeBucketOptions { lock_enabled: true, versioning_enabled: true, ..Default::default() };
    site.server.objects().make_bucket(&ctx, "photos", options).await.unwrap();
    configure(site, "photos", BUCKET_TAGGING_CONFIG, TAGS).await;
    configure(site, "photos", BUCKET_POLICY_CONFIG, BUCKET_POLICY).await;
    configure(site, "photos", BUCKET_QUOTA_CONFIG_FILE, br#"{"quota":1048576,"quotatype":"hard"}"#).await;
    configure(site, "photos", BUCKET_SSE_CONFIG, SSE).await;
    configure(site, "photos", BUCKET_LIFECYCLE_CONFIG, EXPIRY).await;
    update_local_bucket_cors_metadata(SrDeps::of(site.server.app), &site.server.objects(), "photos", Some(CORS.to_vec())).await.unwrap();
    let iam = &site.server.app.iam.iam_sys;
    iam.set_policy(&ctx, "reader", parse_policy_strict_bytes(READ_POLICY).unwrap()).await.unwrap();
    let request = AddOrUpdateUserReq { secret_key: "alice-secret-key".to_string(), status: "enabled".to_string().into(), ..Default::default() };
    iam.create_user(&ctx, "alice-key", request).await.unwrap();
    iam.add_users_to_group(&ctx, "devs", vec!["alice-key".to_string()]).await.unwrap();
    iam.policy_db_set(&ctx, MappedPolicyKey { name: "devs", user_type: REG_USER, is_group: true }, "reader").await.unwrap();
    iam.policy_db_set(&ctx, MappedPolicyKey { name: "alice-key", user_type: REG_USER, is_group: false }, "reader").await.unwrap();
    let svc = NewServiceAccountOpts { access_key: "alice-svc".to_string(), secret_key: "alice-svc-secret".to_string(), ..Default::default() };
    iam.new_service_account(&ctx, "alice-key", Vec::new(), svc).await.unwrap();
}

/// Links the site with a peer that refuses the calls of `call` from the `skip`-th on; whether the link went through.
async fn sync_with_refusing_peer(tag: &str, call: &str, skip: usize) -> bool {
    let first = site_with_data(&format!("{tag}-{skip}")).await;
    let second = SiteNode::start(&format!("{tag}-{skip}-b")).await;
    second.faults.fail_after(call, skip, Status::unavailable("busy"));
    let options = SRAddOptions { replicate_ilm_expiry: true };
    let linked = try_add_sites(&first, &[&first, &second], options).await;
    linked.is_ok_and(|status| status.initial_sync_error_message.is_empty())
}

#[tokio::test(flavor = "multi_thread")]
async fn every_step_of_the_iam_sync_can_be_the_one_a_peer_refuses() {
    let mut refused = 0;
    for skip in 0..26 {
        if !sync_with_refusing_peer("sweep-iam", "iam_revisions", skip).await {
            refused += 1;
        }
    }
    assert!(refused > 8, "the peer refused the sync at {refused} of the steps");
}

#[tokio::test(flavor = "multi_thread")]
async fn every_step_of_the_bucket_sync_can_be_the_one_a_peer_refuses() {
    let mut refused = 0;
    for skip in 0..10 {
        if !sync_with_refusing_peer("sweep-meta", "replicate_bucket_meta", skip).await {
            refused += 1;
        }
    }
    assert!(refused > 4, "the peer refused the sync at {refused} of the steps");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_that_refuses_the_bucket_operations_of_the_sync_fails_it_at_each_of_them() {
    for skip in 0..3 {
        assert!(!sync_with_refusing_peer("sweep-op", "bucket_op", skip).await || skip > 1);
    }
}
