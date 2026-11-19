//! The healing loop: what the site that holds the latest state pushes to the peers that differ.
use crate::fixture::{Linked, linked, make_bucket, system};
use crate::heal_support::{SCHEDULE, has_bucket, heal_until};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{DeleteBucketOptions, MakeBucketOptions, ObjectLayer};
use s3lite_services::admin_types::AddOrUpdateUserReq;
use s3lite_services::cmd::{BUCKET_POLICY_CONFIG, get_sr_bucket_delete_op, BUCKET_QUOTA_CONFIG_FILE, BUCKET_SSE_CONFIG, BUCKET_TAGGING_CONFIG, NewServiceAccountOpts, parse_policy_strict_bytes, update_local_bucket_cors_metadata};
use s3lite_services::cmd::SrDeps;
use s3lite_testkit::site_pair::SiteNode;
use std::time::Duration;

const POLICY: &[u8] = br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::*"]}]}"#;
const TAGS: &[u8] = b"<Tagging><TagSet><Tag><Key>team</Key><Value>blue</Value></Tag></TagSet></Tagging>";
const SSE: &[u8] = b"<ServerSideEncryptionConfiguration><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>AES256</SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>";
const CORS: &[u8] = b"<CORSConfiguration><CORSRule><AllowedOrigin>https://example.com</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule></CORSConfiguration>";
const BUCKET_POLICY: &[u8] = br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":"*","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/*"]}]}"#;

async fn configure(site: &SiteNode, bucket: &str, file: &str, document: &[u8]) {
    site.server.app.buckets.bucket_metadata_sys.update(&Ctx::background(), bucket, file, document.to_vec()).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_the_peer_misses_is_created_there() {
    let Linked { first, second, .. } = linked("heal-create").await;
    first.server.objects().make_bucket(&Ctx::background(), "photos", MakeBucketOptions::default()).await.unwrap();
    heal_until(&first, "bucket on the peer", || has_bucket(&second, "photos")).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_deleted_on_one_site_is_deleted_on_the_peer() {
    let Linked { first, second, .. } = linked("heal-delete").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    let options = DeleteBucketOptions { sr_delete_op: get_sr_bucket_delete_op(true), ..Default::default() };
    first.server.objects().delete_bucket(&Ctx::background(), "photos", options).await.unwrap();
    heal_until(&first, "bucket gone from the peer", || async { !has_bucket(&second, "photos").await }).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn bucket_configurations_the_peer_misses_are_pushed_to_it() {
    let Linked { first, second, .. } = linked("heal-configs").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    configure(&first, "photos", BUCKET_TAGGING_CONFIG, TAGS).await;
    configure(&first, "photos", BUCKET_POLICY_CONFIG, BUCKET_POLICY).await;
    configure(&first, "photos", BUCKET_QUOTA_CONFIG_FILE, br#"{"quota":1048576,"quotatype":"hard"}"#).await;
    configure(&first, "photos", BUCKET_SSE_CONFIG, SSE).await;
    let deps = SrDeps::of(first.server.app);
    update_local_bucket_cors_metadata(deps, &first.server.objects(), "photos", Some(CORS.to_vec())).await.unwrap();
    let metadata = &second.server.app.buckets.bucket_metadata_sys;
    heal_until(&first, "configurations on the peer", || async {
        metadata.get_tagging_config("photos").await.is_ok()
            && metadata.get_bucket_policy("photos").await.is_ok()
            && metadata.get_sse_config("photos").await.is_ok()
            && metadata.get_cors_config_xml("photos").await.is_ok_and(|(xml, _)| !xml.is_empty())
            && metadata.get_quota_config(&Ctx::background(), "photos").await.is_ok_and(|(quota, _)| quota.is_some_and(|quota| quota.quota == 1_048_576))
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn iam_entities_the_peer_misses_are_pushed_to_it() {
    let Linked { first, second, .. } = linked("heal-iam").await;
    let ctx = Ctx::background();
    let iam = &first.server.app.iam.iam_sys;
    iam.set_policy(&ctx, "reader", parse_policy_strict_bytes(POLICY).unwrap()).await.unwrap();
    let request = AddOrUpdateUserReq { secret_key: "alice-secret-key".to_string(), status: "enabled".to_string().into(), ..Default::default() };
    iam.create_user(&ctx, "alice-key", request).await.unwrap();
    iam.add_users_to_group(&ctx, "devs", vec!["alice-key".to_string()]).await.unwrap();
    let options = NewServiceAccountOpts { access_key: "alice-svc".to_string(), secret_key: "alice-svc-secret".to_string(), ..Default::default() };
    iam.new_service_account(&ctx, "alice-key", Vec::new(), options).await.unwrap();
    let other = &second.server.app.iam.iam_sys;
    heal_until(&first, "identities on the peer", || async {
        other.info_policy("reader").is_ok()
            && other.get_user_info(&Ctx::background(), "alice-key").await.is_ok()
            && other.get_group_description("devs").await.is_ok()
            && other.get_service_account(&Ctx::background(), "alice-svc").await.is_ok()
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_replication_configuration_is_configured_again() {
    let Linked { first, second: _second, .. } = linked("heal-replication").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    let metadata = &first.server.app.buckets.bucket_metadata_sys;
    metadata.delete(&Ctx::background(), "photos", s3lite_services::cmd::BUCKET_REPLICATION_CONFIG).await.unwrap();
    assert!(metadata.get_replication_config(&Ctx::background(), "photos").await.is_err());
    heal_until(&first, "replication configuration", || async { metadata.get_replication_config(&Ctx::background(), "photos").await.is_ok() }).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn healing_does_nothing_without_a_setup() {
    let site = SiteNode::start("heal-alone").await;
    site.server.make_bucket("photos").await;
    let app = site.server.app;
    let ctx = Ctx::background().child();
    let (loop_ctx, canceller, objects) = (ctx.clone(), ctx, site.server.objects());
    let healing = tokio::spawn(async move { app.repl.site_replication_sys.heal_with_leadership(&app.repl, &loop_ctx, objects, SCHEDULE).await });
    tokio::time::sleep(Duration::from_millis(400)).await;
    canceller.cancel();
    healing.await.unwrap();
    assert!(!system(&site).is_enabled());
    assert!(has_bucket(&site, "photos").await);
}
