//! The paged listing (it saves its cache as blocks on the drives and reads them back page by page) while the drives lose one
//! kind of call for a while or for good, from every n-th call on: the writer of the blocks and the stream that reads them
//! wait, retry, fall back to a new scan or give up.
use crate::cache_listing::{fill, read_pages};
use crate::fixture::{Cluster, DRIVES};
use s3lite_testkit::drive_faults::Op;
use s3lite_testkit::drive_states::{CacheDamage, Drives};

const LISTING_OPS: [Op; 12] = [
    Op::ReadVersion, Op::ReadXl, Op::ReadAll, Op::ReadFile, Op::ReadFileStream, Op::ListDir, Op::WalkDir, Op::RenameData, Op::CreateFile, Op::WriteMetadata, Op::UpdateMetadata, Op::WriteAll,
];

async fn forget_the_cache(cluster: &Cluster) {
    let everything: Vec<usize> = (0..2 * DRIVES).collect();
    Drives::of(&cluster.drive_paths()).damage_cache(CacheDamage::Remove, &everything);
}

async fn sweep_listing(tag: &str, ops: &[Op], step: usize) {
    let cluster = Cluster::start(tag, 2).await;
    fill(&cluster, 40).await;
    for &op in ops {
        cluster.faults.sweep_loss(op, None, None, step, || forget_the_cache(&cluster), || read_pages(&cluster, None, 7)).await;
        cluster.faults.sweep_loss(op, None, Some(DRIVES), step, || forget_the_cache(&cluster), || read_pages(&cluster, None, 7)).await;
        cluster.faults.sweep_loss(op, None, Some(2 * DRIVES), step, || forget_the_cache(&cluster), || read_pages(&cluster, None, 3)).await;
        cluster.faults.sweep_loss(op, Some(DRIVES..2 * DRIVES), None, step, || forget_the_cache(&cluster), || read_pages(&cluster, None, 7)).await;
        cluster.faults.sweep_loss(op, None, Some(DRIVES), step, || async {}, || read_pages(&cluster, Some((CacheDamage::Cut, &[0, 1, 2, 3])), 7)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_listing_survives_the_loss_of_the_drives_at_each_read() {
    sweep_listing("blips-reads", &LISTING_OPS[..5], 2).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_listing_survives_the_loss_of_the_drives_at_each_walk() {
    sweep_listing("blips-walks", &LISTING_OPS[5..7], 2).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_listing_survives_the_loss_of_the_drives_at_each_write() {
    sweep_listing("blips-writes", &LISTING_OPS[7..], 2).await;
}
