//! The heal of the objects of one erasure set (`heal_erasure_set`) driven directly: what it does without a healing sequence,
//! with buckets that cannot be healed, with buckets the tracker still queues, and with a bucket that is healed already.
use super::fixture::TestServer;
use anyhow::anyhow;
use s3lite_heal::init_background_healing;
use s3lite_heal::heal_ports::HealSlots;
use s3lite_pool_admin::global_heal::ErasureObjectsGlobalHeal1;
use s3lite_pools::{ErasureObjects, SharedHealingTracker};
use s3lite_ports::cmd::healing_tracker::{HealingTracker, init_healing_tracker};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_s3client::pkg::set;
use s3lite_service_core::cmd::{BucketMetadataStore, ObjectIO, buckets, heal};
use s3lite_service_core::cmd::hub_ports::{NotificationRules, RemoteTargetAdministration};
use s3lite_sysio::disk;
use s3lite_types::cmd::BucketInfo;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_ctx::Ctx;
use std::sync::Arc;

const BUCKET: &str = "healed";

struct Bed {
    server: TestServer,
    set: Arc<ErasureObjects>,
    ctx: Ctx,
}

async fn bed(tag: &str, sequence: bool) -> Bed {
    let server = TestServer::start(tag).await;
    let ctx = Ctx::background().child();
    if sequence {
        init_background_healing(server.app, &ctx, server.objects()).await;
    } else {
        server.app.heal.background_heal_state().rw_mutex.write().heal_seq_map.clear();
    }
    server.make_bucket(BUCKET).await;
    server.put_object(BUCKET, "obj", &[3u8; 300_000]).await;
    let set = server.pools().server_pools[0].sets[0].clone();
    Bed { server, set, ctx }
}

impl Bed {
    fn tracker(&self, edit: impl FnOnce(&mut HealingTracker)) -> Arc<SharedHealingTracker> {
        let disk = self.set.get_disks().into_iter().flatten().next().expect("a drive");
        let mut tracker = init_healing_tracker(disk, "heal-set-direct", self.server.pools().sys());
        edit(&mut tracker);
        Arc::new(SharedHealingTracker::new(tracker, self.server.app))
    }

    async fn heal(&self, buckets: &[&str], tracker: Arc<SharedHealingTracker>) -> anyhow::Result<()> {
        let buckets: Vec<String> = buckets.iter().map(ToString::to_string).collect();
        self.set.heal_erasure_set(&self.ctx, &buckets, tracker).await
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_set_cannot_be_healed_without_the_healing_sequence_of_the_node() {
    let bed = bed("heal-set-no-sequence", false).await;

    let failure = bed.heal(&[BUCKET], bed.tracker(|_| {})).await.unwrap_err();

    assert!(failure.to_string().contains("no local healing sequence"), "{failure:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_that_cannot_be_healed_is_retried_by_the_caller() {
    let bed = bed("heal-set-bad-bucket", true).await;

    let failure = bed.heal(&["no-such-bucket"], bed.tracker(|_| {})).await.unwrap_err();

    assert!(!failure.to_string().is_empty());
    bed.ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn buckets_the_tracker_queues_and_the_heal_did_not_reach_fail_the_final_check() {
    let bed = bed("heal-set-queued", true).await;
    let ghost = BucketInfo { name: "ghost".to_string(), ..Default::default() };

    let failure = bed.heal(&[], bed.tracker(|tracker| tracker.set_queued_buckets(&[ghost]))).await.unwrap_err();

    assert!(failure.to_string().contains("not all buckets were healed"), "{failure:#}");
    bed.ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_the_tracker_has_healed_is_passed_over() {
    let bed = bed("heal-set-passed-over", true).await;
    let tracker = bed.tracker(|tracker| tracker.healed_buckets.push(BUCKET.to_string()));

    bed.heal(&[BUCKET], tracker.clone()).await.expect("nothing is left to heal");

    assert_eq!(tracker.snapshot().items_healed, 0);
    bed.ctx.cancel();
}
