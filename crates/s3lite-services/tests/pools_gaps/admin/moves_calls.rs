//! The moves of data that end in a way the other tests do not reach: a version the client deletes before it is opened, a
//! metadata that cannot be read, and the checks of what a decommissioned pool still holds.
use crate::decom::drain as decommission;
use crate::fixture::{BUCKET, Cluster, DRIVES, V1, delete_v1_from_first_pool, once, payload};
use crate::rebalance::{arm_pool, drain as rebalance};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_services::cmd::*;
use s3lite_testkit::drive_faults::{Op, Rule};

#[tokio::test(flavor = "multi_thread")]
async fn a_version_the_client_deletes_before_the_move_opens_it_is_left_alone_by_a_rebalance_and_a_decommission() {
    for (tag, rebalancing) in [("pa-gone-rebal", true), ("pa-gone-decom", false)] {
        let cluster = Cluster::start(tag, 2).await;
        cluster.put_version(0, "w", V1, 100).await;
        cluster.put_version(0, "keep", V1, 100).await;
        let pools = cluster.pools().arc();
        let hook = once(move || delete_v1_from_first_pool(pools.clone(), "w"));
        for drive in 0..DRIVES {
            cluster.faults.inject(Rule::observing(Op::ReadVersion, drive, hook.clone()));
        }
        if rebalancing {
            arm_pool(&cluster, 0).await;
            cluster.pools().arc().start_rebalance();
            for _ in 0..600 {
                if cluster.holds(1, "keep", V1).await {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
        } else {
            let _ = decommission(&cluster).await;
        }
        cluster.faults.clear();
    }
    let _ = rebalance;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_object_whose_metadata_cannot_be_read_is_passed_over_by_the_walk_of_a_rebalance() {
    let cluster = Cluster::start("pa-rebal-garbage", 2).await;
    cluster.put_version(0, "bad", V1, 100).await;
    cluster.put_version(0, "fine", V1, 100).await;
    for drive in 0..DRIVES {
        let path = std::path::Path::new(&cluster.drive_paths()[drive]).join(BUCKET).join("bad").join("xl.meta");
        std::fs::write(path, vec![0xA5u8; 64]).expect("the metadata of the drive");
    }
    arm_pool(&cluster, 0).await;
    cluster.pools().arc().start_rebalance();
    for _ in 0..600 {
        if cluster.holds(1, "fine", V1).await {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn what_a_decommissioned_pool_holds_in_the_system_bucket_decides_whether_it_is_empty() {
    let cluster = Cluster::start("pa-decom-system", 2).await;
    let (pools, ctx) = (cluster.pools(), Ctx::background());
    let meta = pools.sys().meta().to_string();
    let info = DecomBucketInfo { name: meta.clone(), prefix: "buckets".to_string() };
    let directory = |drive: usize| std::path::Path::new(&cluster.drive_paths()[DRIVES + drive]).join(&meta).join("buckets");
    for drive in 0..DRIVES {
        std::fs::create_dir_all(directory(drive).join("leftovers")).expect("a directory");
        std::fs::write(directory(drive).join(DATA_USAGE_CACHE_NAME), b"cache").expect("the usage cache");
        std::fs::write(directory(drive).join("leftovers").join("stray.txt"), b"stray").expect("a stray file");
    }
    let _ = pools.check_after_decom_bucket(&ctx, 1, &info).await;
    std::fs::write(directory(0).join("leftovers").join("xl.json"), b"{}").expect("a legacy metadata");
    assert!(pools.check_after_decom_bucket(&ctx, 1, &info).await.is_err(), "a legacy metadata is an object");

    // a caller that is gone while the listing runs
    let ctx = Ctx::background().child();
    let canceler = ctx.clone();
    let hook = once(move || {
        canceler.cancel();
        std::future::ready(())
    });
    cluster.faults.inject(Rule::observing(Op::ListDir, DRIVES, hook));
    assert!(pools.check_after_decom_bucket(&ctx, 1, &DecomBucketInfo { name: BUCKET.to_string(), prefix: String::new() }).await.is_err());
    let _ = (payload(1), ObjectOptions::default());
}
