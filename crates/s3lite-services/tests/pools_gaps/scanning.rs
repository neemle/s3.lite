//! A scan of the namespace that is canceled while the sets are scanned: the scan ends with the cancellation and the updates
//! of the sets that were not merged yet are left out.
use crate::fixture::{Cluster, DRIVES, payload};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::*;
use s3lite_services::admin_types;
use s3lite_testkit::drive_faults::{DriveHook, Op, Rule};
use std::sync::Arc;

#[tokio::test(flavor = "multi_thread")]
async fn a_scan_that_is_canceled_when_a_set_reads_its_usage_cache_ends_with_the_cancellation() {
    let cluster = Cluster::start("pg3-scan-cancel", 2).await;
    for index in 0..24 {
        cluster.put_in(index % 2, &format!("object-{index}"), &payload(2000), ObjectOptions::default()).await;
    }
    let scan_ctx = Ctx::background().child();
    let cancel: DriveHook = {
        let scan_ctx = scan_ctx.clone();
        Arc::new(move |_drive| {
            let scan_ctx = scan_ctx.clone();
            Box::pin(async move { scan_ctx.cancel() })
        })
    };
    for drive in 0..2 * DRIVES {
        cluster.faults.inject(Rule::observing(Op::ReadAll, drive, cancel.clone()));
    }
    let (sender, mut receiver) = tokio::sync::mpsc::channel(64);
    let scan = cluster.objects().ns_scanner(&scan_ctx, sender, 1, admin_types::HEAL_NORMAL_SCAN);
    let drain = async { while receiver.recv().await.is_some() {} };
    let (result, ()) = tokio::join!(scan, drain);
    assert!(result.is_err(), "the scan was canceled: {result:?}");
}
