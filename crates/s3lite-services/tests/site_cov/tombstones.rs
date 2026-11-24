//! With the tombstones of bucket configurations on, a configuration that was set and removed is reported by the time of its
//! removal, and the initial sync sends the removal as well.
use crate::fixture::{Linked, linked, make_bucket, system};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::MakeBucketOptions;
use s3lite_services::admin_types::SRStatusOptions;
use s3lite_services::cmd::{BUCKET_POLICY_CONFIG, BUCKET_QUOTA_CONFIG_FILE, BUCKET_SSE_CONFIG, BUCKET_TAGGING_CONFIG, initial_bucket_config_replication_event};
use std::sync::atomic::Ordering;

const TAGS: &[u8] = b"<Tagging><TagSet><Tag><Key>team</Key><Value>blue</Value></Tag></TagSet></Tagging>";
const SSE: &[u8] = b"<ServerSideEncryptionConfiguration><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>AES256</SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>";

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_configuration_is_reported_by_the_time_of_its_removal_when_tombstones_are_on() {
    let Linked { first, second, .. } = linked("cov-tombstones").await;
    make_bucket(&first, "photos", MakeBucketOptions::default()).await.unwrap();
    for site in [&first, &second] {
        site.server.app.repl.site_replication_metadata_tombstones.store(true, Ordering::SeqCst);
    }
    let (ctx, metadata) = (Ctx::background(), &first.server.app.buckets.bucket_metadata_sys);
    for (file, document) in [(BUCKET_TAGGING_CONFIG, TAGS), (BUCKET_SSE_CONFIG, SSE), (BUCKET_QUOTA_CONFIG_FILE, br#"{"quota":1048576,"quotatype":"hard"}"#.as_slice())] {
        metadata.update(&ctx, "photos", file, document.to_vec()).await.unwrap();
        metadata.delete(&ctx, "photos", file).await.unwrap();
    }
    let options = SRStatusOptions { buckets: true, entity: s3lite_services::admin_types::SR_BUCKET_ENTITY, entity_value: "photos".to_string(), ..Default::default() };
    let info = system(&first).site_replication_status(&first.server.app.repl, &first.server.objects(), options).await.unwrap();
    let report = &info.bucket_stats["photos"];
    assert_eq!(report.len(), 2);
    let loaded = s3lite_services::cmd::read_bucket_metadata(&ctx, &first.server.objects(), "photos").await.0;
    for file in [BUCKET_TAGGING_CONFIG, BUCKET_POLICY_CONFIG, BUCKET_SSE_CONFIG, BUCKET_QUOTA_CONFIG_FILE] {
        let (event, send) = initial_bucket_config_replication_event(&first.server.app.repl, loaded.clone(), file).unwrap();
        assert!(send || file == BUCKET_POLICY_CONFIG, "{file}: {event:?}");
    }
    first.server.app.repl.site_replication_metadata_tombstones.store(false, Ordering::SeqCst);
    let (_, send) = initial_bucket_config_replication_event(&first.server.app.repl, loaded, BUCKET_TAGGING_CONFIG).unwrap();
    assert!(!send, "a removal is not sent without tombstones");
}
