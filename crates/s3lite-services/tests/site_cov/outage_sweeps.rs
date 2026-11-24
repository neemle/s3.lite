//! Site replication on a site whose drives all lose one kind of call from the n-th call on, for every n (or every few):
//! the stores of the IAM entities, of the bucket configurations and of the site state are not the object layer that the
//! other sweeps wrap, so the `?` behind their reads and writes is taken only when the drives themselves are gone.
use crate::fixture::{add_sites, system};
use crate::sync_sweeps::fill_with_data;
use s3lite_ctx::Ctx;
use s3lite_services::admin_types::{self, PeerInfo, SRAddOptions, SREditOptions, SRGroupInfo, SRIAMItem, SRIAMUser, SRStatusOptions};
use s3lite_time::Timestamp;
use s3lite_testkit::drive_faults::{DriveFaults, Op};
use s3lite_testkit::site_pair::SiteNode;
use std::sync::Arc;

const OPTIONS: SRAddOptions = SRAddOptions { replicate_ilm_expiry: true };

/// A linked pair whose first site has data and drives that fail on demand.
async fn faulty_pair(tag: &str) -> (SiteNode, SiteNode, Arc<DriveFaults>) {
    let (first, drives) = SiteNode::start_faulty(tag).await;
    fill_with_data(&first).await;
    let second = SiteNode::start(&format!("{tag}-b")).await;
    add_sites(&first, &[&first, &second], OPTIONS).await;
    (first, second, drives)
}

fn everything() -> SRStatusOptions {
    SRStatusOptions { buckets: true, policies: true, users: true, groups: true, ilm_expiry_rules: true, peer_state: true, metrics: true, show_deleted: true, ..Default::default() }
}

/// The reading steps of site replication, each run until the drives are gone at each of its calls of `op`.
async fn reading_steps(first: &SiteNode, drives: &Arc<DriveFaults>, op: Op, step: usize) {
    let (sys, repl) = (system(first), &first.server.app.repl);
    let objects = first.server.objects();
    drives.sweep_outage(op, step, || async {}, || async { sys.sync_to_all_peers(repl, OPTIONS).await.is_ok() }).await;
    drives.sweep_outage(op, step, || async {}, || async { sys.heal_buckets(&objects).await.is_ok() }).await;
    drives.sweep_outage(op, step, || async {}, || async { sys.heal_iam_system(repl, &objects).await.is_ok() }).await;
    drives.sweep_outage(op, step, || async {}, || async { sys.heal_iam_deletions(&Ctx::background()).await.is_ok() }).await;
    drives.sweep_outage(op, step, || async {}, || async { sys.compute_site_replication_status(repl, &objects, everything()).await.is_ok() }).await;
    drives.sweep_outage(op, step, || async {}, || async { sys.site_replication_meta_info(repl, &objects, everything()).await.is_ok() }).await;
    drives.sweep_outage(op, step, || async {}, || async { sys.load_from_disk(&objects).await.is_ok() }).await;
    drives.sweep_outage(op, step, || async {}, || async { sys.sync_to_all_peers(repl, SRAddOptions::default()).await.is_ok() }).await;
    let now = Timestamp::now();
    let policy = SRIAMItem { type_: admin_types::SRIAM_ITEM_POLICY.into(), name: "reader".into(), updated_at: now, ..Default::default() };
    let user = SRIAMItem { type_: admin_types::SRIAM_ITEM_IAM_USER.into(), iam_user: Some(SRIAMUser { access_key: "alice-key".into(), is_delete_req: false, user_req: None }), updated_at: now, ..Default::default() };
    let deleted = SRIAMItem { type_: admin_types::SRIAM_ITEM_IAM_USER.into(), iam_user: Some(SRIAMUser { access_key: "gone-key".into(), is_delete_req: true, user_req: None }), updated_at: now, ..Default::default() };
    let group = SRIAMItem { type_: admin_types::SRIAM_ITEM_GROUP_INFO.into(), group_info: Some(SRGroupInfo { update_req: Default::default() }), updated_at: now, ..Default::default() };
    for item in [policy, user, deleted, group] {
        drives.sweep_outage(op, step, || async {}, || async { sys.iam_change_hook(item.clone()).await.is_ok() }).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_reading_steps_survive_the_loss_of_the_drives_at_each_version_read() {
    let (first, _second, drives) = faulty_pair("cov-outage-version").await;
    reading_steps(&first, &drives, Op::ReadVersion, 1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_reading_steps_survive_the_loss_of_the_drives_at_each_metadata_read() {
    let (first, _second, drives) = faulty_pair("cov-outage-xl").await;
    reading_steps(&first, &drives, Op::ReadXl, 1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_reading_steps_survive_the_loss_of_the_drives_at_each_listing() {
    let (first, _second, drives) = faulty_pair("cov-outage-walk").await;
    reading_steps(&first, &drives, Op::WalkDir, 1).await;
    reading_steps(&first, &drives, Op::ListDir, 1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_reading_steps_survive_the_loss_of_the_drives_at_each_whole_file_read() {
    let (first, _second, drives) = faulty_pair("cov-outage-all").await;
    reading_steps(&first, &drives, Op::ReadAll, 1).await;
}

/// The steps that write: the state of the site, the stores of the configurations and of the IAM, the edit of a peer.
async fn writing_steps(first: &SiteNode, second: &SiteNode, drives: &Arc<DriveFaults>, op: Op, step: usize) {
    let (sys, repl) = (system(first), &first.server.app.repl);
    let objects = first.server.objects();
    let peer = PeerInfo { name: "site-b".into(), deployment_id: crate::status_info::id_of(second), endpoint: second.endpoint(), ..Default::default() };
    let ilm = SREditOptions { enable_ilm_expiry_replication: true, ..Default::default() };
    drives.sweep_outage(op, step, || async {}, || async { sys.edit_peer_cluster(repl, PeerInfo::default(), ilm.clone()).await.is_ok() }).await;
    let sync = PeerInfo { sync_state: s3lite_services::admin_types::SYNC_ENABLED.into(), endpoint: String::new(), ..peer.clone() };
    drives.sweep_outage(op, step, || async {}, || async { sys.edit_peer_cluster(repl, sync.clone(), SREditOptions::default()).await.is_ok() }).await;
    drives.sweep_outage(op, step, || async {}, || async { sys.start_resync(repl, &objects, peer.clone()).await.is_ok() }).await;
    drives.sweep_outage(op, step, || async {}, || async { sys.cancel_resync(repl, &objects, peer.clone()).await.is_ok() }).await;
    drives.sweep_outage(op, step, || async {}, || async { sys.sync_to_all_peers(repl, OPTIONS).await.is_ok() }).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_writing_steps_survive_the_loss_of_the_drives_at_each_rename() {
    let (first, second, drives) = faulty_pair("cov-outage-rename").await;
    writing_steps(&first, &second, &drives, Op::RenameData, 1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_writing_steps_survive_the_loss_of_the_drives_at_each_file_write() {
    let (first, second, drives) = faulty_pair("cov-outage-write").await;
    writing_steps(&first, &second, &drives, Op::WriteAll, 1).await;
    writing_steps(&first, &second, &drives, Op::WriteMetadata, 1).await;
}

/// The replication of a bucket to the peer is set up (again) with the drives gone at each call of `op`.
async fn setting_up_replication(first: &SiteNode, second: &SiteNode, drives: &Arc<DriveFaults>, op: Op, step: usize) {
    let (sys, repl) = (system(first), &first.server.app.repl);
    let objects = first.server.objects();
    let endpoints = vec![second.endpoint()];
    let undo = || async { sys.remove_remote_targets_for_endpoint(repl, &objects, &endpoints, false).await.expect("the targets are removed") };
    drives.sweep_outage(op, step, || async { undo().await }, || async { sys.peer_bucket_configure_repl_handler(repl, "photos").await.is_ok() }).await;
    drives.sweep_outage(op, step, || async {}, || async { sys.remove_remote_targets_for_endpoint(repl, &objects, &endpoints, false).await.is_ok() }).await;
    let configure = || async { sys.peer_bucket_configure_repl_handler(repl, "photos").await.expect("the targets are made") };
    drives.sweep_outage(op, step, || async { configure().await }, || async { sys.remove_remote_targets_for_endpoint(repl, &objects, &endpoints, false).await.is_ok() }).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_replication_of_a_bucket_survives_the_loss_of_the_drives_at_each_read() {
    let (first, second, drives) = faulty_pair("cov-outage-setup-read").await;
    setting_up_replication(&first, &second, &drives, Op::ReadVersion, 1).await;
    setting_up_replication(&first, &second, &drives, Op::ReadXl, 1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_replication_of_a_bucket_survives_the_loss_of_the_drives_at_each_write() {
    let (first, second, drives) = faulty_pair("cov-outage-setup-write").await;
    setting_up_replication(&first, &second, &drives, Op::RenameData, 1).await;
    setting_up_replication(&first, &second, &drives, Op::WriteMetadata, 1).await;
    setting_up_replication(&first, &second, &drives, Op::DeleteVersion, 1).await;
}
