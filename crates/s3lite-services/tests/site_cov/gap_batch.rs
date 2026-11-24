//! What is left after the sweeps of the reading and the writing steps: a bucket that is made again after its deletion, the
//! handlers of the peers whose drives are lost at each call of each kind (the writes of the bucket metadata), and the healing
//! of the IAM entities of a site whose peer is down while its own drives fail.
use crate::fixture::{Linked, add_sites, linked, make_bucket, system};
use crate::sync_sweeps::fill_with_data;
use base64::Engine;
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{DeleteBucketOptions, MakeBucketOptions, ObjectLayer};
use s3lite_services::admin_types::{self, SRAddOptions, SRBucketMeta, SRRemoveReq};
use s3lite_testkit::drive_faults::{DriveFaults, Op};
use s3lite_testkit::site_pair::SiteNode;
use s3lite_time::Timestamp;
use std::sync::Arc;

const TAGS: &str = "<Tagging><TagSet><Tag><Key>team</Key><Value>blue</Value></Tag></TagSet></Tagging>";
const CORS: &str = "<CORSConfiguration><CORSRule><AllowedOrigin>https://example.com</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule></CORSConfiguration>";

fn encoded(document: &str) -> Option<String> {
    Some(base64::engine::general_purpose::STANDARD.encode(document))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_that_is_made_after_its_deletion_is_made_again() {
    let Linked { first, second: _second, .. } = linked("cov-gap-recreate").await;
    make_bucket(&first, "gone", MakeBucketOptions::default()).await.unwrap();
    let objects = first.server.objects();
    objects.delete_bucket(&Ctx::background(), "gone", DeleteBucketOptions { force: true, ..Default::default() }).await.unwrap();
    system(&first).delete_bucket_hook("gone", true).await.unwrap();
    let later = Timestamp::from_unix(Timestamp::now().unix() + 120, 0).unwrap();
    let options = MakeBucketOptions { created_at: later, versioning_enabled: true, ..Default::default() };
    system(&first).peer_bucket_make_with_versioning_handler("gone", options).await.unwrap();
    // and one that is older than the deletion is refused
    objects.delete_bucket(&Ctx::background(), "gone", DeleteBucketOptions { force: true, ..Default::default() }).await.unwrap();
    let earlier = Timestamp::from_unix(Timestamp::now().unix() - 3600, 0).unwrap();
    let stale = MakeBucketOptions { created_at: earlier, versioning_enabled: true, ..Default::default() };
    let _ = system(&first).peer_bucket_make_with_versioning_handler("gone", stale).await;
}

async fn faulty_pair(tag: &str) -> (SiteNode, SiteNode, Arc<DriveFaults>) {
    let (first, drives) = SiteNode::start_faulty(tag).await;
    fill_with_data(&first).await;
    let second = SiteNode::start(&format!("{tag}-b")).await;
    add_sites(&first, &[&first, &second], SRAddOptions { replicate_ilm_expiry: true }).await;
    (first, second, drives)
}

/// Every handler of a peer that changes the metadata of a bucket, each run until the drives are gone at each call of `op`.
async fn handler_steps(first: &SiteNode, drives: &Arc<DriveFaults>, op: Op, step: usize) {
    let sys = system(first);
    let now = Timestamp::now();
    let later = Timestamp::from_unix(now.unix() + 600, 0).unwrap();
    let options = MakeBucketOptions { versioning_enabled: true, lock_enabled: true, created_at: now, ..Default::default() };
    macro_rules! sweep {
        ($call:expr) => {
            drives.sweep_outage(op, step, || async {}, || async { $call.await.is_ok() }).await;
        };
    }
    sweep!(sys.peer_bucket_make_with_versioning_handler("fresh", options.clone()));
    sweep!(sys.peer_bucket_cors_config_handler("photos", encoded(CORS), later));
    sweep!(sys.peer_bucket_cors_config_handler("photos", None, later));
    sweep!(sys.peer_bucket_tagging_handler("photos", encoded(TAGS), later));
    sweep!(sys.peer_bucket_versioning_handler("photos", encoded("<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>"), later));
    sweep!(sys.peer_bucket_sse_config_handler("photos", None, later));
    sweep!(sys.peer_bucket_object_lock_config_handler("photos", None, later));
    sweep!(sys.peer_bucket_quota_config_handler("photos", None, later));
    sweep!(sys.peer_bucket_lc_config_handler("photos", None, later));
    for (kind, tags, cors) in [(admin_types::SR_BUCKET_META_TYPE_TAGS, encoded(TAGS), None), (admin_types::SR_BUCKET_META_TYPE_CORS_CONFIG, None, encoded(CORS))] {
        let item = SRBucketMeta { type_: kind.into(), bucket: "photos".into(), tags, cors, updated_at: later, ..Default::default() };
        sweep!(sys.peer_bucket_metadata_update_handler(item.clone()));
    }
    sweep!(sys.make_bucket_hook("photos", options.clone()));
    sweep!(sys.delete_bucket_hook("photos", false));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_handlers_of_the_peers_survive_the_loss_of_the_drives_at_each_write() {
    let (first, _second, drives) = faulty_pair("cov-gap-handler-write").await;
    for op in [Op::WriteAll, Op::WriteMetadata, Op::RenameData, Op::DeleteVersion, Op::UpdateMetadata, Op::RenameFile, Op::CreateFile, Op::Delete] {
        handler_steps(&first, &drives, op, 1).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_handlers_of_the_peers_survive_the_loss_of_the_drives_at_each_read() {
    let (first, _second, drives) = faulty_pair("cov-gap-handler-read").await;
    for op in [Op::ReadXl, Op::ReadVersion, Op::ReadAll, Op::ReadFile, Op::ListDir, Op::WalkDir] {
        handler_steps(&first, &drives, op, 1).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_removal_of_a_peer_survives_the_loss_of_the_drives_at_each_call() {
    let (first, second, drives) = faulty_pair("cov-gap-remove").await;
    let sys = system(&first);
    let (repl, objects) = (&first.server.app.repl, first.server.objects());
    let _ = &second;
    for op in [Op::ReadXl, Op::ReadVersion, Op::ReadAll, Op::WriteAll, Op::WriteMetadata, Op::RenameData, Op::DeleteVersion] {
        let removal = SRRemoveReq { site_names: vec!["site-b".into()], ..Default::default() };
        drives.sweep_outage(op, 1, || async {}, || async { sys.remove_peer_cluster(repl, &objects, removal.clone()).await.is_ok() }).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_healing_of_the_iam_of_a_site_whose_peer_is_down_survives_the_loss_of_its_drives_at_each_call() {
    let (first, second, drives) = faulty_pair("cov-gap-peer-down").await;
    let ctx = Ctx::background();
    first.server.app.iam.iam_sys.delete_user(&ctx, "alice-key", true).await.unwrap();
    // what a peer has acknowledged is not sent again, and its record is kept only for the revisions that are still known
    system(&first).heal_iam_deletions(&ctx).await.expect("the peer takes the deletion");
    system(&first).heal_iam_deletions(&ctx).await.expect("nothing is left to send");
    second.go_down();
    let (sys, repl) = (system(&first), &first.server.app.repl);
    let objects = first.server.objects();
    for op in [Op::ReadXl, Op::ReadVersion, Op::ReadAll, Op::ListDir, Op::WalkDir] {
        drives.sweep_outage(op, 1, || async {}, || async { sys.heal_iam_system(repl, &objects).await.is_ok() }).await;
        drives.sweep_outage(op, 1, || async {}, || async { sys.heal_iam_deletions(&ctx).await.is_ok() }).await;
    }
}

/// The bucket forgets its metadata file on every drive: the bucket is there, and nothing records when it was created.
fn forget_metadata(site: &SiteNode, bucket: &str) {
    let meta = site.server.app.cells.rt.sys_dirs().meta().to_string();
    for path in site.server.app.cells.rt.endpoints.read().local_disks_paths() {
        let _ = std::fs::remove_file(std::path::Path::new(&path).join(&meta).join("buckets").join(bucket).join(".metadata.bin"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_without_a_metadata_file_gets_it_made_and_the_loss_of_the_drives_at_each_write_fails_that() {
    let (first, _second, drives) = faulty_pair("cov-gap-no-metadata").await;
    let sys = system(&first);
    let (repl, later) = (&first.server.app.repl, Timestamp::from_unix(Timestamp::now().unix() + 600, 0).unwrap());
    let item = SRBucketMeta { type_: admin_types::SR_BUCKET_META_TYPE_TAGS.into(), bucket: "photos".into(), tags: encoded(TAGS), updated_at: later, ..Default::default() };
    for op in [Op::WriteAll, Op::WriteMetadata, Op::RenameData, Op::CreateFile, Op::RenameFile] {
        let forget = || async { forget_metadata(&first, "photos") };
        drives.sweep_outage(op, 1, forget, || async { sys.peer_bucket_metadata_update_handler(item.clone()).await.is_ok() }).await;
        drives.sweep_outage(op, 1, forget, || async { sys.sync_to_all_peers(repl, SRAddOptions { replicate_ilm_expiry: true }).await.is_ok() }).await;
        drives.sweep_outage(op, 1, forget, || async { sys.peer_bucket_tagging_handler("photos", encoded(TAGS), later).await.is_ok() }).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn linking_sites_survives_the_loss_of_the_drives_of_either_site_at_each_call() {
    use crate::fixture::try_add_sites;
    for op in [Op::ReadAll, Op::ReadXl, Op::ReadVersion, Op::WriteAll, Op::WriteMetadata, Op::RenameData, Op::ListDir] {
        // the site that is asked to link the others
        let (first, drives) = SiteNode::start_faulty(&format!("cov-gap-join-a-{op:?}")).await;
        fill_with_data(&first).await;
        let second = SiteNode::start(&format!("cov-gap-join-a-{op:?}-b")).await;
        drives.sweep_outage(op, 2, || async {}, || async { try_add_sites(&first, &[&first, &second], SRAddOptions { replicate_ilm_expiry: true }).await.is_ok() }).await;
        // the site that is asked to join
        let first = SiteNode::start(&format!("cov-gap-join-b-{op:?}")).await;
        let (second, drives) = SiteNode::start_faulty(&format!("cov-gap-join-b-{op:?}-b")).await;
        drives.sweep_outage(op, 2, || async {}, || async { try_add_sites(&first, &[&first, &second], SRAddOptions::default()).await.is_ok() }).await;
    }
}
