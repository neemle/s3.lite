//! Linking a site that already has data: its buckets, their configuration and its IAM entities are copied to the new peers.
use crate::fixture::{STATUS_SUCCESS, add_sites, system};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{BucketOptions, MakeBucketOptions, ObjectLayer};
use s3lite_services::admin_types::{AddOrUpdateUserReq, SRAddOptions};
use s3lite_services::cmd::{BUCKET_LIFECYCLE_CONFIG, BUCKET_POLICY_CONFIG, BUCKET_QUOTA_CONFIG_FILE, BUCKET_SSE_CONFIG, BUCKET_TAGGING_CONFIG, MappedPolicyKey, NewServiceAccountOpts, REG_USER, parse_policy_strict_bytes, update_local_bucket_cors_metadata};
use s3lite_services::cmd::SrDeps;
use s3lite_testkit::site_pair::{SiteNode, two_sites};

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
async fn site_with_data(tag: &str) -> SiteNode {
    let site = SiteNode::start(tag).await;
    add_a_configured_bucket(&site).await;
    add_iam_entities(&site).await;
    site
}

/// Makes the locked and versioned bucket "photos" with every kind of configuration.
async fn add_a_configured_bucket(site: &SiteNode) {
    let ctx = Ctx::background();
    let options = MakeBucketOptions { lock_enabled: true, versioning_enabled: true, ..Default::default() };
    site.server.objects().make_bucket(&ctx, "photos", options).await.unwrap();
    configure(site, "photos", BUCKET_TAGGING_CONFIG, TAGS).await;
    configure(site, "photos", BUCKET_POLICY_CONFIG, BUCKET_POLICY).await;
    configure(site, "photos", BUCKET_QUOTA_CONFIG_FILE, br#"{"quota":1048576,"quotatype":"hard"}"#).await;
    configure(site, "photos", BUCKET_SSE_CONFIG, SSE).await;
    configure(site, "photos", BUCKET_LIFECYCLE_CONFIG, EXPIRY).await;
    update_local_bucket_cors_metadata(SrDeps::of(site.server.app), &site.server.objects(), "photos", Some(CORS.to_vec())).await.unwrap();
}

/// Adds a policy, a user in a group, the mappings of both and a service account of the user.
async fn add_iam_entities(site: &SiteNode) {
    let ctx = Ctx::background();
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

#[tokio::test(flavor = "multi_thread")]
async fn the_data_of_the_site_the_request_goes_to_is_copied_to_the_new_peer() {
    let first = site_with_data("sync-data").await;
    let second = SiteNode::start("sync-data-b").await;
    let options = SRAddOptions { replicate_ilm_expiry: true };
    let status = add_sites(&first, &[&first, &second], options).await;
    assert_eq!(status.status, STATUS_SUCCESS);
    assert!(status.initial_sync_error_message.is_empty(), "{}", status.initial_sync_error_message);

    let ctx = Ctx::background();
    let metadata = &second.server.app.buckets.bucket_metadata_sys;
    assert!(second.server.objects().get_bucket_info(&ctx, "photos", BucketOptions::default()).await.is_ok());
    assert!(metadata.get_tagging_config("photos").await.is_ok());
    assert!(metadata.get_bucket_policy("photos").await.is_ok());
    assert!(metadata.get_sse_config("photos").await.is_ok());
    assert!(metadata.get_object_lock_config("photos").await.unwrap().0.enabled());
    assert!(metadata.get_cors_config_xml("photos").await.is_ok_and(|(xml, _)| !xml.is_empty()));
    assert_eq!(metadata.get_quota_config(&ctx, "photos").await.unwrap().0.map(|quota| quota.quota), Some(1_048_576));
    assert_eq!(metadata.get_lifecycle_config("photos").await.unwrap().0.rules[0].id, "expire-old");

    let iam = &second.server.app.iam.iam_sys;
    assert!(iam.info_policy("reader").is_ok());
    assert!(iam.get_user_info(&ctx, "alice-key").await.is_ok());
    assert_eq!(iam.get_group_description("devs").await.unwrap().policy, "reader");
    assert!(iam.get_service_account(&ctx, "alice-svc").await.is_ok());
    assert_eq!(iam.get_user_info(&ctx, "alice-key").await.unwrap().policy_name, "reader");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failing_initial_sync_is_reported_with_the_link_in_place() {
    let first = site_with_data("sync-failing").await;
    let second = SiteNode::start("sync-failing-b").await;
    second.faults.fail("replicate_bucket_meta", tonic::Status::internal("full disk"));
    let status = add_sites(&first, &[&first, &second], SRAddOptions::default()).await;
    assert!(status.success);
    assert!(status.initial_sync_error_message.contains("full disk"), "{status:?}");
    assert!(system(&second).is_enabled());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_other_site_may_not_have_buckets_when_this_one_has() {
    let first = site_with_data("sync-both").await;
    let second = SiteNode::start("sync-both-b").await;
    second.server.make_bucket("elsewhere").await;
    let error = crate::fixture::try_add_sites(&first, &[&first, &second], SRAddOptions::default()).await.unwrap_err();
    assert!(error.to_string().contains("only one cluster may have data"), "{error}");
    let (third, fourth) = two_sites("sync-both-c").await;
    fourth.server.make_bucket("elsewhere").await;
    let error = crate::fixture::try_add_sites(&third, &[&third, &fourth], SRAddOptions::default()).await.unwrap_err();
    assert!(error.to_string().contains("please send your request to the cluster containing data"), "{error}");
}
