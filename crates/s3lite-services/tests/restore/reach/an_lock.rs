use crate::fixture::{BUCKET, Node, eventually, has_restored_copy, payload, rewrite_entry};
use s3lite_ctx::Ctx;
use s3lite_errkit::{find, has};
use s3lite_ports::cmd::{ObjectLayer, ObjectOptions, ObjectRef};
use s3lite_testkit::drive_faults::{DriveFaults, DriveHook, Op, Rule};
use s3lite_types::cmd::{EndpointCtx, InsufficientWriteQuorum, RestoreError, create_server_endpoints};
use s3lite_types::reloc::layout::PoolDisksLayout;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use crate::reach::restore_that::{drive_paths, node_with_object};

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_with_an_unreadable_entry_is_left_out_of_the_status_update() {
    let (node, data) = node_with_object("reach-garbled-entry").await;
    let paths = drive_paths(&node);
    std::fs::write(std::path::Path::new(&paths[3]).join(BUCKET).join("o").join("xl.meta"), b"not an xl.meta").expect("garbled");
    node.restore("o", 1).await.expect("restore on the other drives");
    assert_eq!(node.read_all("o").await, data);
    assert!(has_restored_copy(&node.info("o").await));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_entry_that_keeps_inline_data_keeps_it_in_the_status_update() {
    let (node, _) = node_with_object("reach-inline").await;
    let inline_key = format!("{}inline-data", s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER);
    for drive in 0..4 {
        let key = inline_key.clone();
        let mark_inline = rewrite_entry(move |file_info| {
            file_info.metadata.insert(key.clone(), "true".to_string());
        });
        node.faults.inject(Rule::observing(Op::ReadXl, drive, mark_inline));
    }
    let (status, _) = node.post("o", 1).await.expect("post");
    assert!(status.attempt.is_some());
}

/// Takes the object lock of "o" and never lets it go; `release` runs 300 ms later.
async fn hold_the_object_lock_and_release_later(objects: Arc<dyn ObjectLayer>, release: impl FnOnce() + Send + 'static) {
    let lock = objects.new_object_ns_lock(BUCKET, "o");
    let wait = s3lite_services::domain::kernel::dynamic_timeouts::new_dynamic_timeout(Duration::from_secs(30), Duration::from_secs(30));
    let context = lock.get_lock(&Ctx::background(), &wait).await.expect("lock");
    std::mem::forget((lock, context));
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        release();
    });
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restore_that_loses_its_lock_while_it_waits_for_the_object_lock_is_abandoned() {
    let (node, _) = node_with_object("reach-object-lock").await;
    let (status, posted) = node.post("o", 1).await.expect("post");
    let owner = status.owner.clone().expect("owner");
    let objects = node.objects();
    *node.tier.on_get.lock() = Some(Arc::new(move || {
        let owner = owner.clone();
        Box::pin(hold_the_object_lock_and_release_later(objects.clone(), move || owner.release()))
    }));
    node.rehydrate("o", &status, &posted).await.expect_err("the restore lock was lost while the object lock was awaited");
}
