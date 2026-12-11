use super::*;

#[tokio::test]
async fn a_rejected_mrf_write_reuses_the_serialized_queue_on_the_next_drive() {
    use crate::mrf_drive_tests::MrfDrive;
    use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
    use s3lite_ports::ports::storage::StorageAPI;
    use std::sync::{Arc, Mutex};
    use std::sync::atomic::AtomicBool;

    let dirs = SysDirs::standard();
    let deny_first_write = Arc::new(AtomicBool::new(true));
    let drives: [Arc<MrfDrive>; 2] = std::array::from_fn(|_| Arc::new(MrfDrive {
        saved: Mutex::new(None),
        fail_next_write: deny_first_write.clone(),
        path: crate::mrf_list_path(&dirs),
    }));
    let registry = LocalDrives::new();
    registry.replace_map(drives.iter().enumerate().map(|(index, drive)| {
        (index.to_string(), drive.clone() as Arc<dyn StorageAPI>)
    }).collect());
    let queue = new_mrf_state();
    queue.add_partial_op(operation("first"));
    queue.add_partial_op(operation("second"));

    queue.shutdown(&registry, &dirs).await;
    assert!(!deny_first_write.load(Ordering::SeqCst));
    assert_eq!(drives.iter().filter(|drive| drive.saved.lock().unwrap().is_some()).count(), 1);

    let restarted = new_mrf_state();
    restarted.start_mrf_persistence(&registry, &dirs).await;
    let mut pending = restarted.op_ch_rx.lock().await;
    assert_eq!(pending.try_recv().unwrap().object, "first");
    assert_eq!(pending.try_recv().unwrap().object, "second");
    assert!(pending.try_recv().is_err());
    assert!(drives.iter().all(|drive| drive.saved.lock().unwrap().is_none()));
}

#[tokio::test]
async fn an_unreadable_mrf_list_is_preserved_for_inspection() {
    use crate::mrf_drive_tests::MrfDrive;
    use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
    use s3lite_ports::ports::storage::StorageAPI;
    use std::sync::{Arc, Mutex};

    let dirs = SysDirs::standard();
    let bad_header = header(99, HEAL_MRF_META_VERSION_V1);
    let drive = Arc::new(MrfDrive {
        saved: Mutex::new(Some(bad_header.clone())),
        fail_next_write: Default::default(),
        path: crate::mrf_list_path(&dirs),
    });
    let registry = LocalDrives::new();
    registry.replace_map(std::collections::HashMap::from([
        ("invalid".into(), drive.clone() as Arc<dyn StorageAPI>),
    ]));
    let restarted = new_mrf_state();

    restarted.start_mrf_persistence(&registry, &dirs).await;

    assert!(restarted.op_ch_rx.lock().await.try_recv().is_err());
    assert_eq!(*drive.saved.lock().unwrap(), Some(bad_header));
}
