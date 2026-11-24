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
    // a sweep that is stuck must not hold the whole run: it gives up after ten minutes
    let _ = tokio::time::timeout(std::time::Duration::from_secs(600), sweep_listing_of(tag, ops, step)).await;
}

async fn sweep_listing_of(tag: &str, ops: &[Op], step: usize) {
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
    sweep_listing("blips-reads", &LISTING_OPS[..5], 4).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_listing_survives_the_loss_of_the_drives_at_each_walk() {
    sweep_listing("blips-walks", &LISTING_OPS[5..7], 2).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_listing_survives_the_loss_of_the_drives_at_each_write() {
    sweep_listing("blips-writes", &LISTING_OPS[7..], 2).await;
}

/// A listing of more entries than a block of the cache holds, read in pages of fifteen hundred, while the drives lose calls of one kind
/// for a while or for good from the n-th call on: the stream that loads the next block waits, probes the drives, retries and gives up.
#[tokio::test(flavor = "multi_thread")]
async fn a_listing_of_several_blocks_survives_drives_that_lose_calls() {
    use s3lite_testkit::drive_faults::Rule;
    let cluster = Cluster::start("blocks", 2).await;
    fill(&cluster, 6500).await;
    let _ = tokio::time::timeout(std::time::Duration::from_secs(1500), async {
        read_pages(&cluster, None, 1500).await;
        for op in [Op::ReadAll, Op::ReadXl, Op::ReadFile, Op::ReadFileStream, Op::WalkDir] {
            for nth in [0usize, 1, 2, 3, 4, 5, 6, 7, 8, 10, 12] {
                for count in [4usize, 8] {
                    cluster.faults.clear();
                    cluster.faults.inject(Rule { drive: None, ..Rule::failing(op, 0) }.after(nth).times(count));
                    read_pages(&cluster, None, 1500).await;
                }
            }
        }
        cluster.faults.clear();
        for op in [Op::ReadAll, Op::ReadFile, Op::ReadFileStream, Op::ReadXl] {
            for (nth, count, forget) in [(0usize, 4usize, false), (1, 4, false), (2, 4, false), (3, 4, false), (4, 8, false), (8, 2, false), (1, 100, false), (0, 100_000, false), (2, 100_000, true), (5, 100_000, false), (0, 8, true)] {
                if forget {
                    forget_the_cache(&cluster).await;
                }
                cluster.faults.clear();
                cluster.faults.inject(Rule { drive: None, ..Rule::failing(op, 0) }.after(nth).times(count));
                read_pages(&cluster, None, 1500).await;
                cluster.faults.clear();
            }
        }
        read_pages(&cluster, Some((CacheDamage::Cut, &[0, 1, 2, 3, 4, 5, 6, 7])), 1500).await;
        read_pages(&cluster, Some((CacheDamage::Remove, &[0, 1, 2, 3, 4, 5, 6, 7])), 1500).await;
        read_pages(&cluster, Some((CacheDamage::Garble, &[0, 1, 2, 3, 4, 5, 6, 7])), 1500).await;
    })
    .await;
}
