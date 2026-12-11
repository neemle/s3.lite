use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn lifecycle_filtering_leaves_the_drive_walk_uncapped() {
    let config = crate::internal::bucket::lifecycle::Lifecycle::unmarshal_xml_bytes(
        br#"<LifecycleConfiguration><Rule><ID>prune-old-photos</ID><Filter><Prefix>album/</Prefix></Filter><Status>Enabled</Status><Expiration><Days>3650</Days></Expiration></Rule></LifecycleConfiguration>"#,
    ).unwrap();
    assert!(config.has_expiry());
    let entry = file(COVER, FIRST_VERSION, 1_700_000_000);
    let mut disk = listing_disk(None, Some(walk_bytes(&[entry]).await));
    let drive_limit = Arc::new(AtomicI32::new(-1));
    Arc::get_mut(&mut disk).unwrap().walk_limit = Some(drive_limit.clone());
    let pools = pools_with_disks(vec![disk]);
    let mut options = ListPathOptions {
        lifecycle: Some(Arc::new(config)),
        limit: 1,
        ..listing_options()
    };

    let (page, error) = pools.list_path(&Ctx::background(), &mut options).await;

    assert!(s3lite_errkit::is_stream_end(&error.unwrap()));
    assert_eq!(page.entries().len(), 1);
    assert_eq!(page.entries()[0].name, COVER);
    assert_eq!(drive_limit.load(Ordering::SeqCst), 0);
}
