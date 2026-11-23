//! The history of an object that a purge of all versions deletes by: the versions the drives of every pool hold
//! authoritatively, and what the purge does when a drive cannot be read or its metadata does not decode.
use s3lite_services::cmd::ErasureServerPoolsErasureServerPoolDeleteAll1;
use s3lite_services::cmd::ErasureServerPoolsErasureServerPoolDeleteAll2;
use crate::bed::{heal_queue, is_a};
use crate::fixture::{BUCKET, Cluster, DRIVES, V1, V2};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_testkit::drive_faults::{Op, Rule};
use s3lite_types::cmd::{InsufficientReadQuorum, InsufficientWriteQuorum};

/// The metadata of the object on the drives of the pool is garbage from now on.
fn ruin_metadata(cluster: &Cluster, pool: usize, drives: &[usize], object: &str) {
    for drive in drives {
        let path = std::path::Path::new(&cluster.drive_paths()[pool * DRIVES + drive]).join(BUCKET).join(object).join("xl.meta");
        std::fs::write(path, vec![0xA5u8; 64]).expect("the metadata of the drive");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_history_of_an_object_lists_its_versions_newest_first_with_the_copies_of_every_pool() {
    let cluster = Cluster::start("hd-history", 2).await;
    cluster.put_version(0, "o", V1, 300).await;
    cluster.put_version(1, "o", V1, 200).await;
    cluster.put_version(0, "o", V2, 100).await;
    let marker = cluster.marker_in(0, "o", 10).await;

    let history = cluster.pools().delete_all_history(&Ctx::background(), BUCKET, "o").await.expect("the history");

    assert_eq!(history.iter().map(|version| version.id.as_str()).collect::<Vec<_>>(), [marker.version_id.as_str(), V2, V1]);
    assert_eq!(history[2].copies.iter().map(|copy| copy.pool).collect::<Vec<_>>(), [1, 0], "the newer write of the version first");
    assert_eq!(history[0].copies.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_that_cannot_be_read_does_not_hide_the_history_of_a_set_but_a_drive_that_misses_it_as_well_does() {
    let cluster = Cluster::start("hd-one-drive", 1).await;
    cluster.put_version(0, "o", V1, 300).await;
    cluster.put_version(0, "o", V2, 100).await;
    cluster.faults.inject(Rule::failing(Op::ReadXl, 0));

    let history = cluster.pools().delete_all_history(&Ctx::background(), BUCKET, "o").await.expect("one drive that failed is fewer than half of the drives");
    assert_eq!(history.iter().map(|version| version.id.as_str()).collect::<Vec<_>>(), [V2, V1]);

    // A drive that holds nothing is no unknown drive, but fewer than a majority of the drives hold the versions now.
    std::fs::remove_dir_all(std::path::Path::new(&cluster.drive_paths()[1]).join(BUCKET).join("o")).expect("the object of one drive");
    let refused = cluster.pools().delete_all_history(&Ctx::background(), BUCKET, "o").await.err().expect("two drives hold the versions");
    assert!(is_a::<InsufficientReadQuorum>(&refused), "{refused:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_history_that_half_of_the_drives_cannot_tell_is_refused_with_a_read_quorum_error() {
    let cluster = Cluster::start("hd-quorum", 1).await;
    cluster.put_version(0, "o", V1, 300).await;
    for drive in 0..2 {
        cluster.faults.inject(Rule::failing(Op::ReadXl, drive));
    }

    let refused = cluster.pools().delete_all_history(&Ctx::background(), BUCKET, "o").await.err().expect("two of four drives did not answer");

    assert!(is_a::<InsufficientReadQuorum>(&refused), "{refused:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn metadata_that_does_not_decode_refuses_the_purge_and_queues_a_heal_of_each_version_the_other_drives_hold() {
    let cluster = Cluster::start("hd-undecodable", 1).await;
    cluster.put_version(0, "versions", V1, 300).await;
    cluster.put_version(0, "versions", V2, 100).await;
    cluster.put_null(0, "plain", 100).await;
    let queued = heal_queue(cluster.pools().deps.heal);
    for object in ["versions", "plain"] {
        ruin_metadata(&cluster, 0, &[0, 1], object);
    }

    let history = cluster.pools().delete_all_history(&Ctx::background(), BUCKET, "versions").await.err().expect("half of the drives cannot be decoded");
    assert!(format!("{history:#}").contains("the metadata of a drive did not decode"), "{history:#}");
    assert!(is_a::<InsufficientReadQuorum>(&history), "the refusal is a read quorum error under the report of the decoding: {history:#}");

    for object in ["versions", "plain"] {
        let refused = cluster.pools().delete_all_versions(&Ctx::background(), BUCKET, object, ObjectOptions { delete_all_versions: true, ..Default::default() }).await.expect_err("the purge is refused");
        assert!(is_a::<InsufficientWriteQuorum>(&refused), "{object}: {refused:#}");
    }

    let mut versions: Vec<(String, String)> = queued.lock().iter().map(|operation| (operation.object.clone(), operation.version_id.clone())).collect();
    versions.sort();
    assert_eq!(versions, [("plain".to_string(), "null".to_string()), ("versions".to_string(), V1.to_string()), ("versions".to_string(), V2.to_string())], "one heal for each version that the drives which decode hold, the null version under its name");
}
